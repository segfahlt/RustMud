use super::*;
use crate::carrying::Misfit;

/// Where a container named by a player is: something they carry, or a personal
/// locker in the room whose contents are theirs alone.
#[derive(Clone, Copy)]
pub(super) enum ContainerAt {
    Carried(usize),
    /// Worn: a backpack on the back, a pouch on the belt.
    Worn(EquipSlot),
    Locker,
}

pub(super) enum ContainerError {
    Missing,
    NotContainer(String),
    /// A shared container on the floor: its contents are only reachable once carried.
    OnFloor(String),
}

impl ContainerError {
    fn message(&self, name: &str) -> String {
        match self {
            ContainerError::Missing          => format!("You aren't carrying any '{}'.\n", name),
            ContainerError::NotContainer(s)  => format!("{} isn't a container.\n", s),
            ContainerError::OnFloor(s)       => format!("You'd have to pick up {} first.\n", s),
        }
    }
}

pub(super) fn find_container(container: &str, client_id: u32, state: &GameState) -> Result<(ContainerAt, ObjectTemplate), ContainerError> {
    let registry = &state.world.object_registry;
    let Some(player) = state.players.get(&client_id) else { return Err(ContainerError::Missing) };
    let named = |obj: &ObjectInstance| registry.get(&obj.template_id).filter(|_| obj.matches(container, registry));
    let unseen = state.unseen_here(client_id);
    let floor: Vec<&ObjectInstance> = location_objects(player.core.location, &state.world).iter()
        .filter(|o| !unseen.contains(&o.id))
        .collect();
    let best_container = |objs: &[&ObjectInstance]| objs.iter().enumerate()
        .filter_map(|(i, o)| {
            let t = registry.get(&o.template_id).filter(|t| t.is_container())?;
            Some((o.match_rank(container, registry)?, i, t))
        })
        .min_by_key(|(rank, i, _)| (*rank, *i))
        .map(|(_, i, t)| (i, t));

    // A container wins over anything else of the same name, so carried
    // lockpicks do not hide the locker from `open lock`.
    let carried: Vec<&ObjectInstance> = player.inventory.iter().collect();
    if let Some((idx, tmpl)) = best_container(&carried) {
        return Ok((ContainerAt::Carried(idx), tmpl.clone()));
    }
    let worn: Vec<(EquipSlot, &ObjectInstance)> = EquipSlot::all().into_iter()
        .filter_map(|s| player.equipment.slot(s).as_ref().map(|o| (s, o)))
        .collect();
    let worn_container = worn.iter()
        .filter_map(|(s, o)| {
            let t = registry.get(&o.template_id).filter(|t| t.is_container())?;
            Some((o.match_rank(container, registry)?, *s, t))
        })
        .min_by_key(|(rank, _, _)| *rank);
    if let Some((_, slot, tmpl)) = worn_container {
        return Ok((ContainerAt::Worn(slot), tmpl.clone()));
    }
    if let Some((_, t)) = best_container(&floor) {
        return if t.is_personal() {
            Ok((ContainerAt::Locker, t.clone()))
        } else {
            Err(ContainerError::OnFloor(t.short.clone()))
        };
    }
    match player.inventory.iter().chain(worn.iter().map(|(_, o)| *o)).chain(floor.iter().copied()).find_map(named) {
        Some(t) => Err(ContainerError::NotContainer(t.short.clone())),
        None    => Err(ContainerError::Missing),
    }
}

pub(super) fn container_holds(item: &str, container: &str, client_id: u32, state: &GameState) -> bool {
    let Ok((at, tmpl)) = find_container(container, client_id, state) else { return false };
    let Some(player) = state.players.get(&client_id) else { return false };
    // A closed container answers "closed" whatever is asked for, or the reply would reveal its contents.
    if !is_open(player, at, &tmpl) {
        return true;
    }
    let registry = &state.world.object_registry;
    contents(player, at).iter().any(|o| o.matches(item, registry))
}

fn container_label(at: ContainerAt, tmpl: &ObjectTemplate) -> String {
    match at {
        ContainerAt::Carried(_) | ContainerAt::Worn(_) => tmpl.short.clone(),
        ContainerAt::Locker                            => format!("your {}", tmpl.names.first().map_or("locker", String::as_str)),
    }
}

fn contents_mut(player: &mut Player, at: ContainerAt) -> &mut Vec<ObjectInstance> {
    match at {
        ContainerAt::Carried(idx) => &mut player.inventory[idx].contents,
        ContainerAt::Worn(slot)   => &mut worn_container(player, slot).contents,
        ContainerAt::Locker       => &mut player.locker,
    }
}

const OPEN: &str = "open";

fn is_open(player: &Player, at: ContainerAt, tmpl: &ObjectTemplate) -> bool {
    if !tmpl.is_closeable() {
        return true;
    }
    match at {
        ContainerAt::Carried(idx) => player.inventory[idx].state.as_deref() == Some(OPEN),
        ContainerAt::Worn(slot)   => player.equipment.slot(slot).as_ref().and_then(|o| o.state.as_deref()) == Some(OPEN),
        ContainerAt::Locker       => player.locker_open,
    }
}

fn set_open(player: &mut Player, at: ContainerAt, open: bool) {
    match at {
        ContainerAt::Carried(idx) => player.inventory[idx].state = open.then(|| OPEN.to_string()),
        ContainerAt::Worn(slot)   => worn_container(player, slot).state = open.then(|| OPEN.to_string()),
        ContainerAt::Locker       => player.locker_open = open,
    }
}

fn contents(player: &Player, at: ContainerAt) -> &[ObjectInstance] {
    match at {
        ContainerAt::Carried(idx) => &player.inventory[idx].contents,
        ContainerAt::Worn(slot)   => player.equipment.slot(slot).as_ref().map_or(&[], |o| o.contents.as_slice()),
        ContainerAt::Locker       => &player.locker,
    }
}

/// The worn container `find_container` just found: nothing between the two
/// can take it off.
fn worn_container(player: &mut Player, slot: EquipSlot) -> &mut ObjectInstance {
    player.equipment.slot_mut(slot).as_mut().expect("a worn container found a moment ago")
}

pub(super) fn cmd_put_in(item: &str, container: &str, client_id: u32, state: &mut GameState) -> String {
    let (at, con_tmpl) = match find_container(container, client_id, state) {
        Ok(found) => found,
        Err(e)    => return e.message(container),
    };
    let registry = &state.world.object_registry;
    let carry = &state.stats_cfg.carrying;
    let Some(player) = state.players.get_mut(&client_id) else { return String::new() };
    let con_idx = match at { ContainerAt::Carried(i) => Some(i), _ => None };

    let item_idx = player.inventory.iter().enumerate()
        .filter(|(idx, _)| Some(*idx) != con_idx)
        .filter_map(|(idx, obj)| obj.match_rank(item, registry).map(|r| (r, idx)))
        .min()
        .map(|(_, idx)| idx);
    let Some(item_idx) = item_idx else {
        return format!("You aren't carrying any '{}'.\n", item);
    };

    let label = container_label(at, &con_tmpl);
    if !is_open(player, at, &con_tmpl) {
        return format!("{} is closed.\n", capitalize(&label));
    }
    let held = contents(player, at);
    let item = &player.inventory[item_idx];
    let fitting = carry.how_many_fit(&con_tmpl, held, item, registry);
    if fitting == 0 {
        return match carry.fits(&con_tmpl, held, item, registry) {
            Err(Misfit::TooBig) => format!("{} is too big for {}.\n", capitalize(item.short(registry)), label),
            _                   => format!("There is no room for {} in {}.\n", item.short(registry), label),
        };
    }
    let (item_obj, partly) = if fitting < item.quantity {
        player.inventory[item_idx].quantity -= fitting;
        let part = ObjectInstance { id: uuid::Uuid::new_v4().to_string(), quantity: fitting,
                                    ..player.inventory[item_idx].clone() };
        (part, true)
    } else {
        (player.inventory.remove(item_idx), false)
    };
    let item_short = item_obj.short(registry).to_string();
    let put_qty = item_obj.quantity;
    // Removing the item shifts a carried container that came after it.
    let at = match at {
        ContainerAt::Carried(c) if item_idx < c && !partly => ContainerAt::Carried(c - 1),
        other                                              => other,
    };
    add_stacked(contents_mut(player, at), item_obj, registry);

    if partly {
        format!("You put {item_short} x{put_qty} in {label}; there is no room for the rest.\n")
    } else {
        format!("You put {} in {}.\n", item_short, label)
    }
}

/// Which contents a `get ... from` takes.
pub(super) enum Take<'a> {
    All,
    /// The number `look in` shows beside the item, from 1.
    Nth(usize),
    /// The first item whose keywords start with this.
    First(&'a str),
    /// Every item whose visible name or keywords contain this (the dotted form).
    Every(&'a str),
}

impl<'a> Take<'a> {
    pub(super) fn parse(item: &'a str, dotted: bool) -> Take<'a> {
        if item.eq_ignore_ascii_case("all") || item == "*" {
            Take::All
        } else if let Ok(n) = item.parse::<usize>() {
            Take::Nth(n)
        } else if dotted {
            Take::Every(item)
        } else {
            Take::First(item)
        }
    }
}

fn name_contains(obj: &ObjectInstance, registry: &ObjectRegistry, text: &str) -> bool {
    let text = text.to_lowercase();
    obj.short(registry).to_lowercase().contains(&text)
        || registry.get(&obj.template_id).is_some_and(|t| t.names.iter().any(|n| n.to_lowercase().contains(&text)))
}

pub(super) fn cmd_get_from(item: &str, container: &str, client_id: u32, state: &mut GameState) -> String {
    take_from(Take::parse(item, false), container, client_id, state)
}

pub(super) fn take_from(take: Take, container: &str, client_id: u32, state: &mut GameState) -> String {
    let (at, con_tmpl) = match find_container(container, client_id, state) {
        Ok(found) => found,
        Err(e)    => return e.message(container),
    };
    let registry = &state.world.object_registry;
    let Some(player) = state.players.get_mut(&client_id) else { return String::new() };
    let label = container_label(at, &con_tmpl);
    if !is_open(player, at, &con_tmpl) {
        return format!("{} is closed.\n", capitalize(&label));
    }

    let held = contents(player, at);
    let count = held.len();
    // Places in the container, in order, of what is taken.
    let picked: Vec<usize> = match take {
        Take::All | Take::Nth(_) if count == 0 => return format!("{} is empty.\n", capitalize(&label)),
        Take::All => (0..count).collect(),
        Take::Nth(n) if n == 0 || n > count =>
            return format!("{} holds items 1 to {}.\n", capitalize(&label), count),
        Take::Nth(n) => vec![n - 1],
        Take::First(name) => match best_match(held, name, registry) {
            Some(i) => vec![i],
            None    => return format!("There's no '{}' in {}.\n", name, label),
        },
        Take::Every(text) => {
            let matched: Vec<usize> = (0..count).filter(|&i| name_contains(&held[i], registry, text)).collect();
            if matched.is_empty() {
                return format!("Nothing in {} is called '{}'.\n", label, text);
            }
            matched
        }
    };

    // Out of the locker is the only way here to carry more: from a carried or
    // worn container the weight is on the player already. What is refused, or
    // the rest of a stack, stays where it was, so the numbers in `look in` hold.
    let carry = &state.stats_cfg.carrying;
    let from_locker = matches!(at, ContainerAt::Locker);
    let mut out = String::new();
    let mut gone = 0;
    for i in picked {
        let i = i - gone;
        let mut partly = false;
        let mut obj = if from_locker {
            let held = contents(player, at)[i].clone();
            let room = carry.limit(player).saturating_sub(carry.load(player, registry));
            let each = carry.weight_of(&ObjectInstance { quantity: 1, ..held.clone() }, registry);
            let fits = if held.quantity > 1 { room.checked_div(each).unwrap_or(held.quantity) } else { 0 };
            if carry.weight_of(&held, registry) <= room {
                gone += 1;
                contents_mut(player, at).remove(i)
            } else if fits > 0 {
                contents_mut(player, at)[i].quantity -= fits;
                partly = true;
                ObjectInstance { id: uuid::Uuid::new_v4().to_string(), quantity: fits, ..held }
            } else {
                out.push_str(&format!("You can't carry {} as well. You carry {} of the {} you can manage.\n",
                    held.short(registry), crate::carrying::kg(carry.load(player, registry)),
                    crate::carrying::kg(carry.limit(player))));
                continue;
            }
        } else {
            gone += 1;
            contents_mut(player, at).remove(i)
        };
        if obj.bound_to.is_none() && registry.get(&obj.template_id).is_some_and(|t| t.is_bonded_flag()) {
            obj.bound_to = Some(player.character_id.clone());
        }
        if obj.quantity > 1 {
            out.push_str(&format!("You take {} x{} from {}.\n", obj.short(registry), obj.quantity, label));
        } else {
            out.push_str(&format!("You take {} from {}.\n", obj.short(registry), label));
        }
        if partly {
            out.push_str("That is as many as you can carry.\n");
        }
        add_stacked(&mut player.inventory, obj, registry);
    }
    out
}

pub(super) fn cmd_look_in(container: &str, client_id: u32, state: &GameState) -> String {
    let (at, con_tmpl) = match find_container(container, client_id, state) {
        Ok(found) => found,
        Err(e)    => return e.message(container),
    };
    let registry = &state.world.object_registry;
    let Some(player) = state.players.get(&client_id) else { return String::new() };
    let label = container_label(at, &con_tmpl);
    if !is_open(player, at, &con_tmpl) {
        return format!("You can't look in {label}; it's closed.\n");
    }

    let mut out = String::new();
    if let ContainerAt::Locker = at {
        let note = player.profession.as_deref().and_then(|id| state.creation.profession(id));
        if let Some(prof) = note {
            out.push_str(&format!("{}\n", prof.locker_note));
        }
    }
    let items = contents(player, at);
    if items.is_empty() {
        out.push_str(&format!("{} is empty.\n", capitalize(&label)));
        return out;
    }
    out.push_str(&format!("Inside {}:\n", label));
    for (i, obj) in items.iter().enumerate() {
        if obj.quantity > 1 {
            out.push_str(&format!("  {:>2}. {} x{}\n", i + 1, obj.short(registry), obj.quantity));
        } else {
            out.push_str(&format!("  {:>2}. {}\n", i + 1, obj.short(registry)));
        }
    }
    out
}

pub(super) fn cmd_open(target: &str, client_id: u32, state: &mut GameState) -> String {
    let (at, tmpl) = match find_container(target, client_id, state) {
        Ok(found)                            => found,
        Err(ContainerError::NotContainer(s)) => return format!("You can't open {}.\n", s),
        Err(e)                               => return e.message(target),
    };
    let Some(player) = state.players.get_mut(&client_id) else { return String::new() };
    let label = container_label(at, &tmpl);
    // A container without a lid is always open: opening it just shows what is inside.
    if !tmpl.is_closeable() {
        return cmd_look_in(target, client_id, state);
    }
    if is_open(player, at, &tmpl) {
        return format!("{} is already open.\n", capitalize(&label));
    }
    set_open(player, at, true);
    let opened = match at {
        ContainerAt::Locker                            => format!("The keypad reads your transit ID and locker {} swings open.\n",
            crate::creation::locker_number(&player.character_id)),
        ContainerAt::Carried(_) | ContainerAt::Worn(_) => format!("You open {label}.\n"),
    };
    format!("{opened}{}", cmd_look_in(target, client_id, state))
}

pub(super) fn cmd_close(target: &str, client_id: u32, state: &mut GameState) -> String {
    let (at, tmpl) = match find_container(target, client_id, state) {
        Ok(found)                            => found,
        Err(ContainerError::NotContainer(s)) => return format!("You can't close {}.\n", s),
        Err(e)                               => return e.message(target),
    };
    let Some(player) = state.players.get_mut(&client_id) else { return String::new() };
    let label = container_label(at, &tmpl);
    if !tmpl.is_closeable() {
        return format!("{} doesn't close.\n", capitalize(&label));
    }
    if !is_open(player, at, &tmpl) {
        return format!("{} is already closed.\n", capitalize(&label));
    }
    set_open(player, at, false);
    format!("You close {label}.\n")
}

/// "It is open." or "It is closed." for a closeable container, as this player sees it.
pub(super) fn open_line(obj: &ObjectInstance, client_id: u32, state: &GameState) -> &'static str {
    let Some(tmpl) = state.world.object_registry.get(&obj.template_id) else { return "" };
    let Some(player) = state.players.get(&client_id) else { return "" };
    if !tmpl.is_container() || !tmpl.is_closeable() {
        return "";
    }
    let open = if tmpl.is_personal() {
        player.locker_open
    } else {
        obj.state.as_deref() == Some(OPEN)
    };
    if open { "It is open.\n" } else { "It is closed.\n" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;
    use crate::world::{AreaRef, HexCoord};
    
    use crate::world::object::{ObjectCategory, ObjectTemplate};
    use std::collections::HashMap;
    
    

    // --- container (put in / get from / look in) ---

    #[test]
    fn a_new_character_is_dressed_and_their_locker_filled() {
        let mut state = make_state_with_locker();
        let mut suit = state.world.object_registry["bag"].clone();
        suit.id = "suit".into();
        suit.capacity = 0;
        suit.equip_slot = Some(crate::world::object::EquipSlot::Torso);
        state.world.object_registry.insert("suit".into(), suit);
        for id in [crate::creation::TRANSIT_RECORD, crate::creation::SURVIVAL_GUIDE] {
            let mut t = state.world.object_registry["pebble"].clone();
            t.id = id.into();
            state.world.object_registry.insert(id.into(), t);
        }
        state.creation = serde_json::from_str(r#"{
            "personal_item_count": 1, "worn_at_start": ["suit"],
            "every_locker": [{"template_id": "bag"}],
            "professions": [{"id":"labor","name":"Labor","blurb":"","skills":"","kit":[{"template_id":"pebble"}],
                             "arrival_note":"","locker_note":""}],
            "personal_items": [{"id":"p","group":"","label":"Pebble","blurb":"","template_id":"pebble"}]
        }"#).unwrap();
        let mut draft = crate::creation::Draft::new("Tester");
        for input in ["done", "1", "str 15", "dex 15", "con 15", "done", "1"] {
            draft.input(input, &state.creation, &state.stats_cfg, &state.world.object_registry);
        }
        state.outfit_new_character(CLIENT, &draft);
        let p = &state.players[&CLIENT];
        assert_eq!(p.equipment.torso.as_ref().map(|o| o.template_id.as_str()), Some("suit"));
        let ids: Vec<&str> = p.locker.iter().map(|o| o.template_id.as_str()).collect();
        assert_eq!(ids, vec![crate::creation::TRANSIT_RECORD, crate::creation::SURVIVAL_GUIDE, "bag", "pebble", "pebble"]);
        let snap = state.snapshot_character(CLIENT).unwrap();
        assert_eq!(snap.locker.len(), 5, "the first save carries the locker");
        assert!(snap.equipment.torso.is_some(), "and the clothes");
    }

    #[test]
    fn saved_locker_and_preferences_come_back() {
        let mut state = make_state_with_locker();
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.locker = vec![ObjectInstance::new("pebble")];
        p.preferred_page_length = Some(40);
        let snap = state.snapshot_character(CLIENT).unwrap();
        let loc = state.players[&CLIENT].core.location;
        state.remove_player(CLIENT);
        state.add_player(CLIENT, "tester", "Tester", loc);
        state.restore_saved(CLIENT, &snap);
        let p = &state.players[&CLIENT];
        assert_eq!(p.locker[0].template_id, "pebble");
        assert_eq!(p.preferred_page_length, Some(40));
        assert_eq!(p.inventory.len(), snap.inventory.len());
    }

    #[test]
    fn a_closeable_locker_starts_closed_and_refuses_until_opened() {
        let mut state = make_state_with_locker();
        make_closeable(&mut state, "locker");
        state.players.get_mut(&CLIENT).unwrap().locker = vec![ObjectInstance::new("pebble")];
        let (out, _) = execute(Command::LookIn("locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You can't look in your locker; it's closed.\n");
        let (out, _) = execute(Command::GetFrom { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "Your locker is closed.\n");
        let (out, _) = execute(Command::PutIn { item: "bag".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "Your locker is closed.\n");
        let (out, _) = execute(Command::Get("locker.all".into()), CLIENT, &mut state);
        assert_eq!(out, "Your locker is closed.\n");
        assert_eq!(state.players[&CLIENT].locker.len(), 1);
    }

    #[test]
    fn opening_the_locker_shows_its_contents_and_closing_it_shuts_it() {
        let mut state = make_state_with_locker();
        make_closeable(&mut state, "locker");
        state.players.get_mut(&CLIENT).unwrap().locker = vec![ObjectInstance::new("pebble")];
        let (out, _) = execute(Command::Open("locker".into()), CLIENT, &mut state);
        assert!(out.contains("swings open") && out.contains("1. a pebble"), "got: {out}");
        let (out, _) = execute(Command::Open("locker".into()), CLIENT, &mut state);
        assert_eq!(out, "Your locker is already open.\n");
        let (out, _) = execute(Command::GetFrom { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "You take a pebble from your locker.\n");
        let (out, _) = execute(Command::Close("locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You close your locker.\n");
        let (out, _) = execute(Command::Close("locker".into()), CLIENT, &mut state);
        assert_eq!(out, "Your locker is already closed.\n");
    }

    #[test]
    fn a_closed_locker_does_not_reveal_what_it_holds() {
        let mut state = make_state_with_locker();
        make_closeable(&mut state, "locker");
        state.players.get_mut(&CLIENT).unwrap().inventory.clear();
        state.players.get_mut(&CLIENT).unwrap().locker = vec![ObjectInstance::new("pebble")];
        let (held, _) = execute(Command::Get("pebble locker".into()), CLIENT, &mut state);
        let (absent, _) = execute(Command::Get("feather locker".into()), CLIENT, &mut state);
        assert_eq!(held, "Your locker is closed.\n");
        assert_eq!(absent, held, "the same answer whether or not the item is inside");
    }

    #[test]
    fn each_player_opens_their_own_locker() {
        let mut state = make_state_with_locker();
        make_closeable(&mut state, "locker");
        execute(Command::Open("locker".into()), CLIENT, &mut state);
        let (out, _) = execute(Command::LookIn("locker".into()), 2, &mut state);
        assert_eq!(out, "You can't look in your locker; it's closed.\n", "Bob's locker is still shut");
    }

    #[test]
    fn examining_a_closeable_container_says_whether_it_is_open() {
        let mut state = make_state_with_locker();
        make_closeable(&mut state, "locker");
        let (out, _) = execute(Command::LookAt("locker".into()), CLIENT, &mut state);
        assert!(out.ends_with("\nA tall steel locker.\nIt is closed.\n"), "{out}");
        execute(Command::Open("locker".into()), CLIENT, &mut state);
        let (out, _) = execute(Command::LookAt("locker".into()), CLIENT, &mut state);
        assert!(out.ends_with("\nA tall steel locker.\nIt is open.\n"), "{out}");
        let (out, _) = execute(Command::LookAt("bag".into()), CLIENT, &mut state);
        assert!(out.ends_with("\nA sturdy canvas bag.\n"), "a bag with no lid says nothing about it: {out}");
    }

    #[test]
    fn a_carried_closeable_case_opens_and_closes() {
        let mut state = make_state_with_container();
        make_closeable(&mut state, "bag");
        let (out, _) = execute(Command::PutIn { item: "pebble".into(), container: "bag".into() }, CLIENT, &mut state);
        assert_eq!(out, "A canvas bag is closed.\n");
        let (out, _) = execute(Command::Open("bag".into()), CLIENT, &mut state);
        assert_eq!(out, "You open a canvas bag.\nA canvas bag is empty.\n");
        let (out, _) = execute(Command::PutIn { item: "pebble".into(), container: "bag".into() }, CLIENT, &mut state);
        assert_eq!(out, "You put a pebble in a canvas bag.\n");
    }

    #[test]
    fn a_bag_without_a_lid_does_not_close() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::Close("bag".into()), CLIENT, &mut state);
        assert_eq!(out, "A canvas bag doesn't close.\n");
    }

    #[test]
    fn locker_contents_belong_to_each_player() {
        let mut state = make_state_with_locker();
        state.players.get_mut(&CLIENT).unwrap().locker.push(ObjectInstance::new("pebble"));
        let (mine, _) = execute(Command::Open("locker".into()), CLIENT, &mut state);
        assert!(mine.contains("Inside your locker") && mine.contains("a pebble"), "got: {mine}");
        let (bobs, _) = execute(Command::LookIn("locker".into()), 2, &mut state);
        assert!(bobs.contains("Your locker is empty"), "got: {bobs}");
    }

    #[test]
    fn get_from_locker_and_put_back() {
        let mut state = make_state_with_locker();
        execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].locker.len(), 1);
        assert!(!state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "pebble"));
        let (out, _) = execute(Command::GetFrom { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "You take a pebble from your locker.\n");
        assert!(state.players[&CLIENT].locker.is_empty());
    }

    #[test]
    fn carried_lockpicks_do_not_hide_the_locker() {
        let mut state = make_state_with_locker();
        make_closeable(&mut state, "locker");
        state.world.object_registry.get_mut("pebble").unwrap().names = vec!["lockpicks".into()];
        let (out, _) = execute(Command::Open("lock".into()), CLIENT, &mut state);
        assert!(out.contains("swings open"), "the carried pebble is named 'lockpicks'; got: {out}");
    }

    /// Stackable pebbles that weigh and take next to nothing.
    fn tiny_pebbles(state: &mut GameState) {
        let pebble = state.world.object_registry.get_mut("pebble").unwrap();
        pebble.flags = vec![ObjectFlag::Stackable];
        pebble.weight = crate::world::object::Weight::Tiny;
        pebble.volume = crate::world::object::Volume::Tiny;
    }

    #[test]
    fn stacks_taken_from_the_locker_merge_with_carried_ones() {
        let mut state = make_state_with_locker();
        tiny_pebbles(&mut state);
        state.world.object_registry.get_mut("locker").unwrap().capacity = 200;
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.inventory.retain(|o| o.template_id != "pebble");
        p.inventory.push(ObjectInstance::new_stack("pebble", 20));
        p.locker = vec![ObjectInstance::new_stack("pebble", 50)];
        let (out, _) = execute(Command::GetFrom { item: "all".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "You take a pebble x50 from your locker.\n");
        let pebbles: Vec<u32> = state.players[&CLIENT].inventory.iter()
            .filter(|o| o.template_id == "pebble").map(|o| o.quantity).collect();
        assert_eq!(pebbles, vec![70]);
        execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new_stack("pebble", 5));
        execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].locker.len(), 1, "stacks merge in the locker too");
        assert_eq!(state.players[&CLIENT].locker[0].quantity, 75);
    }

    #[test]
    fn opening_a_gate_is_refused_plainly() {
        let mut state = make_state_with_locker();
        state.world.object_registry.get_mut("locker").unwrap().capacity = 0;
        let (out, _) = execute(Command::Open("locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You can't open a cargo locker.\n");
    }

    #[test]
    fn get_without_from_takes_from_a_container() {
        let mut state = make_state_with_locker();
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.locker = vec![ObjectInstance::new("pebble"), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::Get("pebble locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a pebble from your locker.\n");
        let (out, _) = execute(Command::Get("all locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a canvas bag from your locker.\n");
        assert!(state.players[&CLIENT].locker.is_empty());
    }

    #[test]
    fn dotted_form_takes_all_or_by_number_or_by_name() {
        let mut state = make_state_with_locker();
        let fill = |state: &mut GameState| state.players.get_mut(&CLIENT).unwrap().locker =
            vec![ObjectInstance::new("pebble"), ObjectInstance::new("bag")];
        for target in ["locker.all", "locker.*"] {
            fill(&mut state);
            execute(Command::Get(target.into()), CLIENT, &mut state);
            assert!(state.players[&CLIENT].locker.is_empty(), "{target}");
        }
        fill(&mut state);
        let (out, _) = execute(Command::Get("locker.2".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a canvas bag from your locker.\n");
        let (out, _) = execute(Command::Get("locker.pebble".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a pebble from your locker.\n");
    }

    #[test]
    fn dotted_name_takes_every_item_whose_name_contains_it() {
        let mut state = make_state_with_locker();
        let mut photo = ObjectInstance::new("pebble");
        photo.custom_name = Some("a Personal photo".to_string());
        state.players.get_mut(&CLIENT).unwrap().locker =
            vec![ObjectInstance::new("bag"), photo, ObjectInstance::new("pebble"), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::Get("locker.personal".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a Personal photo from your locker.\n", "names you see count, in any case");
        let (out, _) = execute(Command::Get("locker.anv".into()), CLIENT, &mut state);
        assert_eq!(out.lines().count(), 2, "both canvas bags, matched mid-word: {out}");
        let ids: Vec<&str> = state.players[&CLIENT].locker.iter().map(|o| o.template_id.as_str()).collect();
        assert_eq!(ids, vec!["pebble"]);
        let (out, _) = execute(Command::Get("locker.rope".into()), CLIENT, &mut state);
        assert_eq!(out, "Nothing in your locker is called 'rope'.\n");
    }

    #[test]
    fn numbers_match_the_look_in_listing() {
        let mut state = make_state_with_locker();
        state.players.get_mut(&CLIENT).unwrap().locker =
            vec![ObjectInstance::new("pebble"), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::LookIn("locker".into()), CLIENT, &mut state);
        assert!(out.contains("   1. a pebble\n   2. a canvas bag\n"), "got: {out}");
        let (out, _) = execute(Command::GetFrom { item: "3".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "Your locker holds items 1 to 2.\n");
        let (out, _) = execute(Command::GetFrom { item: "1".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "You take a pebble from your locker.\n");
    }

    #[test]
    fn dotted_form_with_no_container_is_not_found() {
        let mut state = make_state_with_locker();
        let (out, _) = execute(Command::Get("crate.all".into()), CLIENT, &mut state);
        assert_eq!(out, "You don't see any 'crate.all' here.\n");
    }

    #[test]
    fn get_number_and_container_takes_that_item() {
        let mut state = make_state_with_locker();
        state.players.get_mut(&CLIENT).unwrap().locker =
            vec![ObjectInstance::new("pebble"), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::Get("2 locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a canvas bag from your locker.\n");
    }

    #[test]
    fn a_dot_in_the_item_name_falls_back_to_the_spaced_form() {
        let mut state = make_state_with_locker();
        state.world.object_registry.get_mut("pebble").unwrap().names = vec!["st. jude medal".into()];
        state.players.get_mut(&CLIENT).unwrap().locker = vec![ObjectInstance::new("pebble")];
        let (out, _) = execute(Command::Get("st. jude locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a pebble from your locker.\n");
    }

    #[test]
    fn a_stack_goes_in_as_far_as_there_is_room() {
        let mut state = make_state_with_locker();
        tiny_pebbles(&mut state);
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.inventory.retain(|o| o.template_id != "pebble");
        p.inventory.push(ObjectInstance::new_stack("pebble", 8));
        p.locker = vec![ObjectInstance::new("bag"), ObjectInstance::new_stack("pebble", 5)];
        let (out, _) = execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "You put a pebble x5 in your locker; there is no room for the rest.\n");
        assert_eq!(state.players[&CLIENT].locker[1].quantity, 10, "the bag's 10 and 10 pebbles fill the 20");
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "pebble" && o.quantity == 3));
        let (out, _) = execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "There is no room for a pebble in your locker.\n");
    }

    #[test]
    fn something_bigger_than_the_container_does_not_go_in() {
        let mut state = make_state_with_container();
        state.world.object_registry.get_mut("pebble").unwrap().volume = crate::world::object::Volume::Large;
        let (out, _) = execute(Command::PutIn { item: "pebble".into(), container: "bag".into() }, CLIENT, &mut state);
        assert_eq!(out, "A pebble is too big for a canvas bag.\n");
    }

    #[test]
    fn the_locker_gives_nothing_that_would_go_over_the_carry_limit() {
        let mut state = make_state_with_locker();
        state.world.object_registry.get_mut("bag").unwrap().weight = crate::world::object::Weight::Heavy;
        state.players.get_mut(&CLIENT).unwrap().stats.abilities.str = 0;
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.locker = vec![ObjectInstance::new("bag"), ObjectInstance::new("bag"), ObjectInstance::new("pebble")];
        let (out, _) = execute(Command::GetFrom { item: "all".into(), container: "locker".into() }, CLIENT, &mut state);
        assert!(out.starts_with("You can't carry a canvas bag as well. You carry 11.0 kg of the 20.0 kg"), "{out}");
        assert!(out.contains("You take a pebble from your locker."), "{out}");
        let ids: Vec<&str> = state.players[&CLIENT].locker.iter().map(|o| o.template_id.as_str()).collect();
        assert_eq!(ids, ["bag", "bag"], "both bags stay");
    }

    #[test]
    fn the_locker_gives_as_much_of_a_stack_as_can_be_carried_and_keeps_its_order() {
        let mut state = make_state_with_locker();
        state.world.object_registry.get_mut("pebble").unwrap().flags = vec![ObjectFlag::Stackable];
        state.players.get_mut(&CLIENT).unwrap().stats.abilities.str = 0;
        state.stats_cfg.carrying.base = 45;
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.inventory.clear();
        p.locker = vec![ObjectInstance::new_stack("pebble", 10), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::Get("1 locker".into()), CLIENT, &mut state);
        assert_eq!(out, "You take a pebble x4 from your locker.\nThat is as many as you can carry.\n", "1 kg each, 4.5 kg allowed");
        let p = &state.players[&CLIENT];
        assert_eq!((p.locker[0].template_id.as_str(), p.locker[0].quantity), ("pebble", 6), "the rest stays first");
        assert_ne!(p.locker[0].id, p.inventory[0].id, "two stacks, two ids");
        let (out, _) = execute(Command::Get("1 locker".into()), CLIENT, &mut state);
        assert!(out.starts_with("You can't carry a pebble as well."), "{out}");
        assert_eq!(state.players[&CLIENT].locker[0].quantity, 6);
    }

    #[test]
    fn stacks_with_different_owners_stay_apart() {
        let mut state = make_state_with_locker();
        tiny_pebbles(&mut state);
        let mut mine = ObjectInstance::new_stack("pebble", 2);
        mine.bound_to = Some("tester".into());
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.inventory.retain(|o| o.template_id != "pebble");
        p.inventory.push(mine);
        p.locker = vec![ObjectInstance::new_stack("pebble", 5)];
        execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].locker.len(), 2);
    }

    #[test]
    fn get_number_of_a_floor_stack_is_not_taken_from_a_carried_bag() {
        let mut state = make_state_with_container();
        let mut pebbles = state.world.object_registry["pebble"].clone();
        pebbles.names.push("bag".into());
        pebbles.flags = vec![ObjectFlag::Stackable];
        state.world.object_registry.insert("pebble".into(), pebbles);
        let loc = state.players[&CLIENT].core.location;
        let PlayerLocation::Area { zone_q, zone_r, area_id } = loc else { panic!() };
        state.world.get_area_mut(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id }).unwrap()
            .objects.push(ObjectInstance::new_stack("pebble", 5));
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.inventory.retain(|o| o.template_id != "pebble");
        p.inventory[0].contents = vec![ObjectInstance::new("bag"), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::Get("2 bag".into()), CLIENT, &mut state);
        assert_eq!(out, "You pick up a pebble x2.\n");
        assert_eq!(state.players[&CLIENT].inventory[0].contents.len(), 2, "the carried bag is untouched");
    }

    #[test]
    fn a_two_word_miss_is_not_taken_from_a_carried_container() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::Get("red bag".into()), CLIENT, &mut state);
        assert_eq!(out, "You don't see any 'red bag' here.\n");
    }

    #[test]
    fn picking_up_and_dropping_keep_owned_stacks_apart() {
        let mut state = make_state_with_container();
        state.world.object_registry.get_mut("pebble").unwrap().flags = vec![ObjectFlag::Stackable];
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.inventory.retain(|o| o.template_id != "pebble");
        let mut mine = ObjectInstance::new_stack("pebble", 2);
        mine.bound_to = Some("tester".into());
        p.inventory.push(mine);
        let loc = p.core.location;
        let PlayerLocation::Area { zone_q, zone_r, area_id } = loc else { panic!() };
        let area = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
        state.world.get_area_mut(area).unwrap().objects.push(ObjectInstance::new_stack("pebble", 5));
        execute(Command::Get("pebble".into()), CLIENT, &mut state);
        let stacks = state.players[&CLIENT].inventory.iter().filter(|o| o.template_id == "pebble").count();
        assert_eq!(stacks, 2, "the floor pebbles do not join the bound stack");
    }

    #[test]
    fn get_two_words_with_no_container_is_still_not_found() {
        let mut state = make_state_with_locker();
        let (out, _) = execute(Command::Get("shiny rock".into()), CLIENT, &mut state);
        assert_eq!(out, "You don't see any 'shiny rock' here.\n");
    }

    #[test]
    fn get_all_from_locker_empties_it() {
        let mut state = make_state_with_locker();
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.locker = vec![ObjectInstance::new("pebble"), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::GetFrom { item: "all".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out.lines().count(), 2, "got: {out}");
        assert!(state.players[&CLIENT].locker.is_empty());
        let (out, _) = execute(Command::GetFrom { item: "all".into(), container: "locker".into() }, CLIENT, &mut state);
        assert!(out.contains("Your locker is empty"), "got: {out}");
    }

    #[test]
    fn locker_respects_capacity() {
        let mut state = make_state_with_locker();
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.locker = vec![ObjectInstance::new("bag"), ObjectInstance::new("bag")];
        let (out, _) = execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "There is no room for a pebble in your locker.\n");
    }

    #[test]
    fn locker_cannot_be_reached_from_elsewhere() {
        let mut state = make_state_with_container();
        state.players.get_mut(&CLIENT).unwrap().locker.push(ObjectInstance::new("pebble"));
        let (out, _) = execute(Command::Open("locker".into()), CLIENT, &mut state);
        assert!(out.contains("aren't carrying any 'locker'"), "got: {out}");
    }

    #[test]
    fn opening_a_bag_without_a_lid_shows_what_is_inside() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::Open("bag".into()), CLIENT, &mut state);
        assert_eq!(out, "A canvas bag is empty.\n");
        let (out, _) = execute(Command::Open("pebble".into()), CLIENT, &mut state);
        assert_eq!(out, "You can't open a pebble.\n");
    }

    #[test]
    fn things_answer_to_any_part_of_their_visible_name() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::LookAt("canvas".into()), CLIENT, &mut state);
        assert!(out.ends_with("\nA sturdy canvas bag.\n"), "a word that is not a keyword: {out}");
        let (out, _) = execute(Command::Drop("canvas bag".into()), CLIENT, &mut state);
        assert!(out.contains("You drop a canvas bag"), "{out}");
        let (out, _) = execute(Command::Get("canv".into()), CLIENT, &mut state);
        assert!(out.contains("You pick up a canvas bag"), "{out}");
        state.players.get_mut(&CLIENT).unwrap().inventory.iter_mut()
            .find(|o| o.template_id == "pebble").unwrap().custom_name = Some("a pebble called 'Old-Rocky'".into());
        for name in ["rocky", "old-rocky", "pebble called"] {
            let (out, _) = execute(Command::LookAt(name.into()), CLIENT, &mut state);
            assert!(out.ends_with("\nA small smooth pebble.\n"), "{name}: {out}");
        }
        let (out, _) = execute(Command::Examine("a".into()), CLIENT, &mut state);
        assert!(out.contains("You don't see any 'a' here."), "an article alone names nothing: {out}");
    }

    #[test]
    fn examine_names_what_it_found_and_where() {
        let mut state = make_state_with_container();
        let mut terminal = state.world.object_registry["gate"].clone();
        terminal.id = "roster".into();
        terminal.names = vec!["roster".into()];
        terminal.short = "a large data terminal".into();
        terminal.connects_to_room = None;
        terminal.state_lines = Some(HashMap::from([("default".to_string(),
            "A large data terminal displays the landing roster.".to_string())]));
        state.world.object_registry.insert("roster".into(), terminal);
        state.world.get_area_mut(AreaRef { zone: HexCoord::new(0, 0), area_id: 1 }).unwrap()
            .objects.push(ObjectInstance::new("roster"));
        let (out, _) = execute(Command::Examine("term".into()), CLIENT, &mut state);
        assert!(out.starts_with("{C}A large data terminal [here]{/}\n"), "a fixture answers to its name: {out}");
        let (out, _) = execute(Command::Examine("displays".into()), CLIENT, &mut state);
        assert!(out.contains("You don't see any"), "but not to every word of its room line: {out}");
        let (out, _) = execute(Command::Examine("peb".into()), CLIENT, &mut state);
        assert!(out.starts_with("{G}A pebble [carried]{/}\n"), "{out}");
        state.players.get_mut(&CLIENT).unwrap().inventory.retain(|o| o.template_id != "pebble");
        state.players.get_mut(&CLIENT).unwrap().equipment.main_hand = Some(ObjectInstance::new("pebble"));
        let (out, _) = execute(Command::Examine("peb".into()), CLIENT, &mut state);
        assert!(out.starts_with("{Y}A pebble [worn]{/}\n"), "{out}");
    }

    #[test]
    fn a_name_a_player_wrote_cannot_colour_other_text() {
        let mut state = make_state_with_container();
        state.players.get_mut(&CLIENT).unwrap().inventory.iter_mut()
            .find(|o| o.template_id == "pebble").unwrap().custom_name =
            Some(crate::color::escape_player_text("a pebble called '{R}Red'"));
        let (out, _) = execute(Command::LookAt("pebble".into()), CLIENT, &mut state);
        assert!(out.starts_with("{G}A pebble called '{{R}Red' [carried]{/}"), "{out}");
        let item = state.players.get_mut(&CLIENT).unwrap().inventory.iter()
            .position(|o| o.template_id == "pebble").unwrap();
        let pebble = state.players.get_mut(&CLIENT).unwrap().inventory.remove(item);
        state.players.get_mut(&CLIENT).unwrap().equipment.main_hand = Some(pebble);
        state.add_player(7, "brin-id", "Brin", start_loc());
        let (out, _) = execute(Command::Examine("tester".into()), 7, &mut state);
        assert!(out.contains("Holding:{/}\n  * a pebble called '{{R}Red'"), "{out}");
    }

    #[test]
    fn look_glances_and_examine_looks_closely() {
        let mut state = make_state_with_container();
        let mut terminal = state.world.object_registry["gate"].clone();
        terminal.id = "roster".into();
        terminal.names = vec!["roster".into()];
        terminal.connects_to_room = None;
        terminal.state_lines = Some(HashMap::from([("default".to_string(), "A terminal hums.".to_string())]));
        terminal.look = Some("A list of every arrival.".into());
        terminal.description = "The roster has 640 entries.".into();
        state.world.object_registry.insert("roster".into(), terminal);
        state.world.get_area_mut(AreaRef { zone: HexCoord::new(0, 0), area_id: 1 }).unwrap()
            .objects.push(ObjectInstance::new("roster"));
        let (out, _) = execute(Command::LookAt("roster".into()), CLIENT, &mut state);
        assert!(out.ends_with("\nA list of every arrival.\n"), "a fixture's glance: {out}");
        let (out, _) = execute(Command::Examine("roster".into()), CLIENT, &mut state);
        assert!(out.ends_with("\nThe roster has 640 entries.\n"), "its own detail, nothing added: {out}");

        let (out, _) = execute(Command::LookAt("bag".into()), CLIENT, &mut state);
        assert!(out.ends_with("\nA sturdy canvas bag.\n"), "no look line: the description: {out}");
        let (out, _) = execute(Command::Examine("bag".into()), CLIENT, &mut state);
        assert!(out.contains("A sturdy canvas bag.\n{c}Small and light, in good condition.{/}\n"), "{out}");
        assert!(out.contains("Inside:\n") || out.contains("It is empty."), "a carried bag shows its contents: {out}");
        execute(Command::PutIn { item: "pebble".into(), container: "bag".into() }, CLIENT, &mut state);
        let (out, _) = execute(Command::Examine("bag".into()), CLIENT, &mut state);
        assert!(out.contains("It is mostly empty.\nInside:\n  a pebble\n"), "one small pebble in room for five: {out}");
        execute(Command::Drop("bag".into()), CLIENT, &mut state);
        let (out, _) = execute(Command::Examine("bag".into()), CLIENT, &mut state);
        assert!(out.starts_with("{C}A canvas bag [here]{/}") && !out.contains("Inside") && !out.contains("pick up"),
            "a bag on the floor: no contents, and no stray refusal: {out}");
        state.world.object_registry.get_mut("bag").unwrap().material = crate::world::object::Material::Fabric;
        let (out, _) = execute(Command::Examine("bag".into()), CLIENT, &mut state);
        assert!(out.contains("{c}Made of fabric; small and light, in good condition.{/}"), "{out}");
    }

    #[test]
    fn examine_shows_what_a_creature_wears() {
        let mut state = make_state();
        for t in [crate::mob::player::gear_tests::gear("harness", "torso", false),
                  crate::mob::player::gear_tests::gear("spear", "weapon", false)] {
            state.world.object_registry.insert(t.id.clone(), t);
        }
        let tmpl: MonsterTemplate = serde_json::from_value(serde_json::json!({
            "id": "raider", "names": ["raider"], "short": "a raider",
            "description": "A scarred raider.", "room_look": "A raider lurks here.",
            "health_min": 5, "health_max": 5, "equipment": ["harness", "spear"],
            "combat": { "attack": 1, "defense": 1, "damage_min": 1, "damage_max": 2, "xp_value": 1 },
        })).unwrap();
        state.world.mob_registry.insert(tmpl.id.clone(), tmpl.clone());
        let raider = MonsterInstance::spawn(901, &tmpl, start_loc()).dressed(&tmpl, &state.world.object_registry);
        state.monsters.insert(901, raider);
        let (out, _) = execute(Command::Examine("raider".into()), CLIENT, &mut state);
        assert!(out.ends_with("{c}It looks unhurt.{/}\n{c}Wearing:{/}\n  * a harness\n{c}Holding:{/}\n  * a spear\n"), "{out}");
        let (out, _) = execute(Command::LookAt("raider".into()), CLIENT, &mut state);
        assert!(!out.contains("Wearing"), "a glance shows no gear: {out}");
    }

    #[test]
    fn examine_finds_a_creature_here() {
        let mut state = make_state();
        let tmpl: MonsterTemplate = serde_json::from_value(serde_json::json!({
            "id": "murththex", "names": ["murththex"], "short": "a murththex",
            "description": "A low, many-legged scavenger.", "room_look": "A murththex scavenges here.",
            "health_min": 5, "health_max": 5,
            "combat": { "attack": 1, "defense": 1, "damage_min": 1, "damage_max": 2, "xp_value": 1 },
        })).unwrap();
        state.world.mob_registry.insert(tmpl.id.clone(), tmpl.clone());
        state.monsters.insert(900, MonsterInstance::spawn(900, &tmpl, start_loc()));
        let (out, _) = execute(Command::LookAt("mur".into()), CLIENT, &mut state);
        assert_eq!(out, "{R}A murththex [creature]{/}\nA low, many-legged scavenger.\n");
        let (out, _) = execute(Command::Examine("mur".into()), CLIENT, &mut state);
        assert!(out.ends_with("scavenger.\n{c}It looks unhurt.{/}\n"), "examine adds its condition, and nothing worn: {out}");
        state.monsters.get_mut(&900).unwrap().dead = true;
        let (out, _) = execute(Command::Examine("mur".into()), CLIENT, &mut state);
        assert!(out.contains("You don't see any 'mur' here."), "a dead one is gone: {out}");
        state.monsters.get_mut(&900).unwrap().dead = false;
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let (out, _) = execute(Command::Examine("mur".into()), CLIENT, &mut state);
        assert!(out.contains("You don't see any 'mur' here."), "only creatures in the same place: {out}");
    }

    #[test]
    fn other_players_can_be_examined() {
        let mut state = make_state();
        state.add_player(7, "brin-id", "Brin", start_loc());
        state.players.get_mut(&7).unwrap().description = Some("A wiry figure.".into());
        let (out, _) = execute(Command::LookAt("bri".into()), CLIENT, &mut state);
        assert_eq!(out, "{M}Brin [player]{/}\nA wiry figure.\n");
        let (out, _) = execute(Command::Examine("bri".into()), CLIENT, &mut state);
        assert!(out.ends_with("A wiry figure.\n{c}Nothing worn or held.{/}\n"), "{out}");
        let (out, _) = execute(Command::Examine("tester".into()), 7, &mut state);
        assert!(out.contains("Nothing about them stands out."), "{out}");
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let (out, _) = execute(Command::Examine("brin".into()), CLIENT, &mut state);
        assert!(out.contains("You don't see any 'brin' here."), "only players in the same place: {out}");
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        state.add_player(8, "the-id", "The", start_loc());
        let (out, _) = execute(Command::LookAt("the".into()), CLIENT, &mut state);
        assert!(out.starts_with("{M}The [player]{/}"), "a name that is also an article: {out}");
        state.add_player(9, "theo-id", "Theo", start_loc());
        state.add_player(10, "thea-id", "Thea", start_loc());
        for _ in 0..5 {
            let (out, _) = execute(Command::LookAt("the".into()), CLIENT, &mut state);
            assert!(out.starts_with("{M}The [player]{/}"), "an exact name wins: {out}");
            let (out, _) = execute(Command::LookAt("thE".into()), CLIENT, &mut state);
            assert!(out.starts_with("{M}The [player]{/}"), "{out}");
        }
        state.remove_player(8);
        let (out, _) = execute(Command::LookAt("the".into()), CLIENT, &mut state);
        assert!(out.starts_with("{M}Thea [player]{/}"), "then the first by name, every time: {out}");
    }

    #[test]
    fn a_description_survives_a_save() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().description = Some("A tall figure.".into());
        let snap = state.snapshot_character(CLIENT).unwrap();
        state.players.get_mut(&CLIENT).unwrap().description = None;
        state.restore_saved(CLIENT, &snap);
        assert_eq!(state.players[&CLIENT].description.as_deref(), Some("A tall figure."));
    }

    #[test]
    fn reading_data_uses_the_items_own_description() {
        let mut state = make_state();
        state.world.object_registry.insert("letter".to_string(), ObjectTemplate {
            id: "letter".to_string(), names: vec!["letter".to_string()],
            short: "a letter".to_string(), room_look: String::new(),
            description: "A letter.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Data,
            weight: Default::default(), volume: Default::default(), material: Default::default(),
            flags: vec![], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        let mut letter = ObjectInstance::new("letter");
        letter.custom_desc = Some("A letter to my sister.".to_string());
        state.players.get_mut(&CLIENT).unwrap().inventory.push(letter);
        let (out, _) = execute(Command::Read("letter".into()), CLIENT, &mut state);
        assert_eq!(out, "A letter to my sister.\n");
    }

    #[test]
    fn put_in_moves_item_into_container() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::PutIn { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        assert!(out.contains("put"), "got: {out}");
        assert!(!state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "pebble"));
        let bag = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "bag").unwrap();
        assert_eq!(bag.contents.len(), 1);
    }

    #[test]
    fn put_in_non_container_gives_error() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::PutIn { item: "bag".to_string(), container: "pebble".to_string() }, CLIENT, &mut state);
        assert!(out.contains("isn't a container"), "got: {out}");
    }

    #[test]
    fn get_from_moves_item_to_inventory() {
        let mut state = make_state_with_container();
        execute(Command::PutIn { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        let (out, _) = execute(Command::GetFrom { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        assert!(out.contains("take"), "got: {out}");
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "pebble"));
        let bag = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "bag").unwrap();
        assert!(bag.contents.is_empty());
    }

    #[test]
    fn get_from_missing_item_gives_error() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::GetFrom { item: "sword".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        assert!(out.contains("no 'sword'"), "got: {out}");
    }

    #[test]
    fn look_in_empty_container() {
        let mut state = make_state_with_container();
        let (out, _) = execute(Command::LookIn("bag".to_string()), CLIENT, &mut state);
        assert!(out.contains("empty"), "got: {out}");
    }

    #[test]
    fn look_in_lists_contents() {
        let mut state = make_state_with_container();
        execute(Command::PutIn { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        let (out, _) = execute(Command::LookIn("bag".to_string()), CLIENT, &mut state);
        assert!(out.contains("pebble"), "got: {out}");
    }

    #[test]
    fn container_full_rejects_further_items() {
        let mut state = make_state_with_container();
        // fill the bag (room for 50) with 5 small pebbles
        for _ in 0..5 {
            state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("pebble"));
        }
        for _ in 0..5 {
            execute(Command::PutIn { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        }
        // One more pebble remains in inventory; try to put it in
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("pebble"));
        let (out, _) = execute(Command::PutIn { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        assert!(out.contains("no room"), "got: {out}");
    }

    // --- containers, quantities and stacks ---

    #[test]
    fn a_keyword_beats_a_word_of_another_name() {
        let mut state = make_state_with_container();
        let mut vial = plain_template("vial", 0);
        vial.short = "a sealed vial of Earth soil".into();
        let mut stamp = plain_template("stamp", 0);
        stamp.names = vec!["seal".into()];
        stamp.short = "a notary's embossing stamp".into();
        state.world.object_registry.insert("vial".into(), vial);
        state.world.object_registry.insert("stamp".into(), stamp);
        let inv = &mut state.players.get_mut(&CLIENT).unwrap().inventory;
        inv.push(ObjectInstance::new("vial"));
        inv.push(ObjectInstance::new("stamp"));
        let (out, _) = execute(Command::Drop("seal".into()), CLIENT, &mut state);
        assert!(out.contains("embossing stamp"), "the keyword wins though the vial comes first: {out}");
        let (out, _) = execute(Command::Drop("seal".into()), CLIENT, &mut state);
        assert!(out.contains("sealed vial"), "with no keyword left, a word of the name: {out}");
    }

    #[test]
    fn container_holding_nodrop_item_cannot_be_dropped() {
        let mut state = make_state_with_gated_items();
        state.world.object_registry.insert("sack".to_string(), plain_template("sack", 50));
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("sack"));
        let (out, _) = execute(Command::PutIn { item: "key".into(), container: "sack".into() }, CLIENT, &mut state);
        assert!(out.contains("You put"), "got: {out}");
        let (out, _) = execute(Command::Drop("sack".to_string()), CLIENT, &mut state);
        assert!(out.contains("can't drop a sack while it holds a key"), "got: {out}");
        assert!(state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "sack"));
        assert!(state.world.get_area(AreaRef { zone: HexCoord::new(0, 0), area_id: 1 }).unwrap()
            .objects.iter().all(|o| o.template_id != "sack"));
    }

    #[test]
    fn container_with_bonded_item_nested_deeper_cannot_be_dropped() {
        let mut state = make_state_with_gated_items();
        state.world.object_registry.insert("sack".to_string(), plain_template("sack", 5));
        state.world.object_registry.insert("pouch".to_string(), plain_template("pouch", 5));
        let mut pouch = ObjectInstance::new("pouch");
        pouch.contents.push(ObjectInstance::new("pass"));
        let mut sack = ObjectInstance::new("sack");
        sack.contents.push(pouch);
        state.players.get_mut(&CLIENT).unwrap().inventory.push(sack);
        let (out, _) = execute(Command::Drop("sack".to_string()), CLIENT, &mut state);
        assert!(out.contains("while it holds an access pass"), "got: {out}");
    }

    #[test]
    fn container_with_ordinary_contents_can_be_dropped() {
        let mut state = make_state();
        state.world.object_registry.insert("sack".to_string(), plain_template("sack", 5));
        state.world.object_registry.insert("pebble".to_string(), plain_template("pebble", 0));
        let mut sack = ObjectInstance::new("sack");
        sack.contents.push(ObjectInstance::new("pebble"));
        state.players.get_mut(&CLIENT).unwrap().inventory.push(sack);
        let (out, _) = execute(Command::Drop("sack".to_string()), CLIENT, &mut state);
        assert!(out.contains("You drop a sack"), "got: {out}");
    }

    #[test]
    fn drop_a_bare_number_does_not_drop_the_first_item() {
        let mut state = make_state_with_data_items();
        let before = state.players[&CLIENT].inventory.len();
        let (out, _) = execute(Command::Drop("5".to_string()), CLIENT, &mut state);
        assert!(out.contains("aren't carrying any '5'"), "got: {out}");
        assert_eq!(state.players[&CLIENT].inventory.len(), before);
    }

    #[test]
    fn parse_qty_target_needs_a_name_after_the_number() {
        assert_eq!(parse_qty_target("5"), (0, "5"));
        assert_eq!(parse_qty_target("5 "), (0, "5 "));
        assert_eq!(parse_qty_target("3 scrap"), (3, "scrap"));
        assert_eq!(parse_qty_target("scrap"), (0, "scrap"));
    }

    #[test]
    fn eating_from_a_stack_consumes_one() {
        let mut state = make_state_with_consumables();
        let player = state.players.get_mut(&CLIENT).unwrap();
        player.inventory.retain(|o| o.template_id != "ration");
        let mut stack = ObjectInstance::new("ration");
        stack.quantity = 3;
        player.inventory.push(stack);
        execute(Command::Eat("ration".to_string()), CLIENT, &mut state);
        let left = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "ration").unwrap();
        assert_eq!(left.quantity, 2);
    }
}
