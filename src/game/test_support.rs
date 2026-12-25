use super::*;
use crate::world::{Area, AreaRef, HexCoord, Room, World, Zone};
use crate::world::hex::{ExitDestination, FixtureRef};
use crate::world::object::{ObjectCategory, ObjectTemplate};
use std::collections::HashMap;
use crate::world::EvolutionStage;

pub(super) const CLIENT: u32 = 0;
pub(super) const ROOM_ID: u32 = 10;

pub(super) fn start_loc() -> PlayerLocation {
    PlayerLocation::area(HexCoord::new(0, 0), 1)
}

pub(super) fn make_state() -> GameState {
    let mut world = World::new();

    // Register a gateway fixture template and spawn an instance into area 2.
    let gate_tmpl = ObjectTemplate {
        id:           "gate".to_string(),
        names:        vec!["gate".to_string()],
        short:        String::new(),
        room_look:    String::new(),
        description:  String::new(),
        look:        None,
        read:         None,
        category:     ObjectCategory::Structural,
        weight:       Default::default(),
        volume:       Default::default(),
        material:     Default::default(),
        flags:        vec![],
        value:        0,
        equip_slot:       None,
        health_restore:   0,
        consume_message:  None, treatment: None, study: None, teaches: None,
        capacity:         0,
        state_lines:      None,
        permanence:       None,
        minimum_stage:    None,
        connects_to_room: Some(ROOM_ID),
        direction:        None,
        coherence_driven: false,
        persist_state:    false,
    };
    world.object_registry.insert("gate".to_string(), gate_tmpl);

    let mut zone = Zone::new(HexCoord::new(0, 0), "Test Zone", "");
    zone.add_area(Area {
        id: 1,
        name: "Start Area".to_string(),
        description: "The starting area.".to_string(),
        exits: HashMap::from([
            (Direction::North, AreaRef { zone: HexCoord::new(0, 0), area_id: 2 }),
        ]),
        ..Area::default()
    });
    zone.add_area(Area {
        id: 2,
        name: "North Area".to_string(),
        description: "North of start.".to_string(),
        exits: HashMap::from([
            (Direction::South, AreaRef { zone: HexCoord::new(0, 0), area_id: 1 }),
        ]),
        objects: vec![ObjectInstance::new("gate")],
        ..Area::default()
    });
    world.add_zone(zone);

    // Room connected back to area 2 via fixture ref.
    world.add_room(Room {
        id:                  ROOM_ID,
        name:                "Test Room".to_string(),
        description:         "A test room.".to_string(),
        breadcrumb_zone:     "Test Zone".to_string(),
        breadcrumb_building: "Test Building".to_string(),
        exits: HashMap::from([
            (Direction::South, ExitDestination::Fixture(FixtureRef {
                zone:       HexCoord::new(0, 0),
                area_id:    2,
                fixture_id: "gate".to_string(),
            })),
        ]),
        objects:    vec![],
        mob_spawns: vec![],
        shop:       None,
        bank:       false,
    });

    let mut state = GameState::new(world);
    state.add_player(CLIENT, "tester", "Tester", start_loc());
    state
}

pub(super) fn gmcp(state: &mut GameState) -> Vec<(u32, String, serde_json::Value)> {
    let ids: Vec<u32> = state.players.keys().copied().collect();
    state.gmcp_clients.extend(ids);
    state.take_gmcp().into_iter()
        .map(|(id, m, d)| (id, m, serde_json::from_str(&d).unwrap()))
        .collect()
}

/// The messages one client got, by name.
pub(super) fn sent_to(sent: &[(u32, String, serde_json::Value)], client: u32) -> Vec<(&str, &serde_json::Value)> {
    sent.iter().filter(|(id, _, _)| *id == client).map(|(_, m, d)| (m.as_str(), d)).collect()
}

pub(super) fn named<'a>(sent: &'a [(u32, String, serde_json::Value)], client: u32, message: &str) -> Vec<&'a serde_json::Value> {
    sent.iter().filter(|(id, m, _)| *id == client && m == message).map(|(_, _, d)| d).collect()
}

pub(super) fn make_state_with_data_items() -> GameState {
    let mut state = make_state();
    let registry = &mut state.world.object_registry;

    // A Data item with an explicit read field.
    registry.insert("note".to_string(), ObjectTemplate {
        id: "note".to_string(),
        names: vec!["note".to_string()],
        short: "a note".to_string(),
        room_look: "A note lies here.".to_string(),
        description: "A scrap of paper.".to_string(),
        look:        None,
        read: Some("The note says: meet me at dawn.".to_string()),
        category: ObjectCategory::Data,
        weight: Default::default(), volume: Default::default(),
        material: Default::default(), flags: vec![], value: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        coherence_driven: false, persist_state: false,
    });

    // A Data item with no read field — falls back to description.
    registry.insert("photo".to_string(), ObjectTemplate {
        id: "photo".to_string(),
        names: vec!["photo".to_string()],
        short: "a photograph".to_string(),
        room_look: String::new(),
        description: "A faded photograph.".to_string(),
        look:        None,
        read: None,
        category: ObjectCategory::Data,
        weight: Default::default(), volume: Default::default(),
        material: Default::default(), flags: vec![], value: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        coherence_driven: false, persist_state: false,
    });

    // A non-Data item with no read field.
    registry.insert("knife".to_string(), ObjectTemplate {
        id: "knife".to_string(),
        names: vec!["knife".to_string()],
        short: "a knife".to_string(),
        room_look: "A knife lies here.".to_string(),
        description: "A plain knife.".to_string(),
        look:        None,
        read: None,
        category: ObjectCategory::Weapon,
        weight: Default::default(), volume: Default::default(),
        material: Default::default(), flags: vec![], value: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        coherence_driven: false, persist_state: false,
    });

    state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("note"));
    state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("photo"));
    state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("knife"));
    state
}

pub(super) fn make_state_with_gated_items() -> GameState {
    let mut state = make_state();
    let registry = &mut state.world.object_registry;

    registry.insert("relic".to_string(), ObjectTemplate {
        id: "relic".to_string(), names: vec!["relic".to_string()],
        short: "an alien relic".to_string(), room_look: "An alien relic rests here.".to_string(),
        description: "A pulsing fragment of alien origin.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Quest,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 0,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    registry.insert("pass".to_string(), ObjectTemplate {
        id: "pass".to_string(), names: vec!["pass".to_string(), "access pass".to_string()],
        short: "an access pass".to_string(), room_look: "An access pass sits here.".to_string(),
        description: "A Corporate access pass, biometrically encoded.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Bonded,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![ObjectFlag::Bonded], value: 50,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    registry.insert("nodrop_key".to_string(), ObjectTemplate {
        id: "nodrop_key".to_string(), names: vec!["key".to_string()],
        short: "a key".to_string(), room_look: "A key rests here.".to_string(),
        description: "A key.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Tool,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![ObjectFlag::NoDrop], value: 0,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });

    // Seed a relic and a pass on the floor of start area, a key in inventory.
    let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
    state.world.get_area_mut(start).unwrap().objects.push(ObjectInstance::new("relic"));
    state.world.get_area_mut(start).unwrap().objects.push(ObjectInstance::new("pass"));
    state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("nodrop_key"));
    state
}

pub(super) fn make_state_with_container() -> GameState {
    let mut state = make_state();
    let registry = &mut state.world.object_registry;

    registry.insert("bag".to_string(), ObjectTemplate {
        id: "bag".to_string(), names: vec!["bag".to_string()],
        short: "a canvas bag".to_string(), room_look: String::new(),
        description: "A sturdy canvas bag.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Container,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 10,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 50,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    registry.insert("pebble".to_string(), ObjectTemplate {
        id: "pebble".to_string(), names: vec!["pebble".to_string()],
        short: "a pebble".to_string(), room_look: String::new(),
        description: "A small smooth pebble.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Component,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 0,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });

    let inv = &mut state.players.get_mut(&CLIENT).unwrap().inventory;
    inv.push(ObjectInstance::new("bag"));
    inv.push(ObjectInstance::new("pebble"));
    state
}

/// A personal locker on the floor where the test player stands, with a second
/// player in the same place.
pub(super) fn make_state_with_locker() -> GameState {
    let mut state = make_state_with_container();
    state.world.object_registry.insert("locker".to_string(), ObjectTemplate {
        id: "locker".to_string(), names: vec!["locker".to_string()],
        short: "a cargo locker".to_string(), room_look: String::new(),
        description: "A tall steel locker.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Structural,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![ObjectFlag::Personal], value: 0,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 20,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    let loc = state.players[&CLIENT].core.location;
    let PlayerLocation::Area { zone_q, zone_r, area_id } = loc else { panic!("test player starts outdoors") };
    state.world.get_area_mut(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id }).unwrap()
        .objects.push(ObjectInstance::new("locker"));
    state.add_player(2, "bob", "Bob", loc);
    state
}

pub(super) fn make_closeable(state: &mut GameState, id: &str) {
    state.world.object_registry.get_mut(id).unwrap().flags.push(ObjectFlag::Closeable);
}

pub(super) fn make_state_with_stackables() -> GameState {
    let mut state = make_state();

    state.world.object_registry.insert("scrap".to_string(), ObjectTemplate {
        id: "scrap".to_string(), names: vec!["scrap".to_string(), "scrap metal".to_string()],
        short: "scrap metal".to_string(), room_look: "Some scrap metal lies here.".to_string(),
        description: "Salvaged metal fragments.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Component,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![ObjectFlag::Stackable, ObjectFlag::Salvaged], value: 2,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });

    // Place a floor stack of 5 scraps in area 1 (start area)
    let mut floor_stack = ObjectInstance::new("scrap");
    floor_stack.quantity = 5;
    let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
    state.world.get_area_mut(start).unwrap().objects.push(floor_stack);

    state
}

pub(super) fn make_state_with_equip_items() -> GameState {
    let mut state = make_state();
    let registry = &mut state.world.object_registry;

    registry.insert("knife".to_string(), ObjectTemplate {
        id: "knife".to_string(), names: vec!["knife".to_string()],
        short: "a hunting knife".to_string(), room_look: String::new(),
        description: "A sturdy hunting knife.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Weapon,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 10, equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    registry.insert("baton".to_string(), ObjectTemplate {
        id: "baton".to_string(), names: vec!["baton".to_string()],
        short: "a stun baton".to_string(), room_look: String::new(),
        description: "A Corporate-issue stun baton.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Weapon,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 30, equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    registry.insert("vest".to_string(), ObjectTemplate {
        id: "vest".to_string(), names: vec!["vest".to_string()],
        short: "a corporate vest".to_string(), room_look: String::new(),
        description: "Standard Corporate body armor.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Armor,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 50, equip_slot: Some(EquipSlot::Torso), health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    registry.insert("gloves".to_string(), ObjectTemplate {
        id: "gloves".to_string(), names: vec!["gloves".to_string()],
        short: "work gloves".to_string(), room_look: String::new(),
        description: "Worn leather work gloves.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Armor,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 5, equip_slot: Some(EquipSlot::Hands), health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });

    let inv = &mut state.players.get_mut(&CLIENT).unwrap().inventory;
    inv.push(ObjectInstance::new("knife"));
    inv.push(ObjectInstance::new("baton"));
    inv.push(ObjectInstance::new("vest"));
    inv.push(ObjectInstance::new("gloves"));
    state
}

pub(super) fn give_gear(state: &mut GameState, items: &[(&str, &str, bool)]) {
    for (id, slot, two_handed) in items {
        let t = crate::mob::player::gear_tests::gear(id, slot, *two_handed);
        state.world.object_registry.insert(t.id.clone(), t);
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new(*id));
    }
}

pub(super) fn make_state_with_consumables() -> GameState {
    let mut state = make_state();

    state.world.object_registry.insert("ration".to_string(), ObjectTemplate {
        id: "ration".to_string(), names: vec!["ration".to_string(), "ration bar".to_string()],
        short: "a ration bar".to_string(), room_look: String::new(),
        description: "A compressed food block.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Consumable,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 5,
        equip_slot: None, health_restore: 20, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    state.world.object_registry.insert("stimpak".to_string(), ObjectTemplate {
        id: "stimpak".to_string(), names: vec!["stimpak".to_string()],
        short: "a stimpak".to_string(), room_look: String::new(),
        description: "An auto-injector loaded with coagulant and stimulant compounds.".to_string(),
        look:        None,
        read: None, category: ObjectCategory::Consumable,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 40,
        equip_slot: None, health_restore: 50, capacity: 0,
        consume_message: Some("The injector fires. Warmth spreads through your arm.".to_string()),
        treatment: Some(crate::world::object::Treatment { skill: "medicine".to_string(), difficulty: 15.0 }), study: None, teaches: None,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });
    state.world.object_registry.insert("rock".to_string(), ObjectTemplate {
        id: "rock".to_string(), names: vec!["rock".to_string()],
        short: "a rock".to_string(), room_look: String::new(),
        description: "A grey rock.".to_string(), read: None,
        look:        None,
        category: ObjectCategory::Component,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 0,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity: 0,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    });

    let inv = &mut state.players.get_mut(&CLIENT).unwrap().inventory;
    inv.push(ObjectInstance::new("ration"));
    inv.push(ObjectInstance::new("stimpak"));
    inv.push(ObjectInstance::new("rock"));
    state
}

pub(super) fn plain_template(id: &str, capacity: u32) -> ObjectTemplate {
    ObjectTemplate {
        id: id.to_string(), names: vec![id.to_string()],
        short: format!("a {id}"), room_look: String::new(),
        description: String::new(), read: None,
        look:        None,
        category: ObjectCategory::Component,
        weight: Default::default(), volume: Default::default(), material: Default::default(),
        flags: vec![], value: 0,
        equip_slot: None, health_restore: 0, consume_message: None, treatment: None, study: None, teaches: None, capacity,
        state_lines: None, permanence: None, minimum_stage: None,
        connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
    }
}

pub(super) const GAME_DAY: u64 = crate::clock::GAME_SECS_PER_DAY;

pub(super) fn area2() -> AreaRef { AreaRef { zone: HexCoord::new(0, 0), area_id: 2 } }

/// Moves the game clock so that "now" is `game_secs`.
pub(super) fn set_game_time(state: &mut GameState, game_secs: u64) {
    let unix_ms = unix_ms_now();
    state.clock = GameClock { unix_ms, game_secs, real_minutes_per_game_day: 120, seen_ms: unix_ms };
}

/// Also sets Coherence to 0, so holds run at their configured length.
pub(super) fn set_stage(state: &mut GameState, stage: EvolutionStage) {
    state.world.zones_mut().for_each(|z| z.coherence = 0);
    let evo = &mut state.world.get_area_mut(area2()).unwrap().evolution;
    evo.stage = stage;
    evo.stage_since = 0;
}

pub(super) fn help_paged(state: &mut GameState) -> String {
    let (out, _) = execute(Command::Help(None), CLIENT, state);
    state.page(CLIENT, format!("{out}\n{{c}}>{{/}} "))
}

pub(super) fn pref(state: &mut GameState, input: &str) -> String {
    execute(crate::commands::parse(input).unwrap(), CLIENT, state).0
}
