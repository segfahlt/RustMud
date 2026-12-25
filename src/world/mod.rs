use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

pub mod area;
pub mod evolution;
pub mod hex;
pub mod loader;
pub mod mob_gen;
pub mod mob_template;
pub mod npc_template;
pub mod object;
pub mod room;
pub mod worldmap;
pub mod zone;

pub use area::Area;
pub use hex::{
    AreaRef, EvolutionStage, ExitDestination, FixtureRef, HexCoord, PlayerLocation,
};
pub use mob_template::{CombatStats, DamageType, FoodChainTier, LifeStage, Lifecycle, LootEntry, MobRegistry, MobStats, MonsterTemplate, StatRange, StatRanges};
pub use object::{FixturePermanence, ObjectInstance, ObjectRegistry, ObjectTemplate};
pub use room::{Direction, Room, Shop};
pub use worldmap::WorldMap;
pub use zone::{Zone, ZoneSpawn};

/// Floor objects after a restart, and what was dropped from the save.
/// Play neither creates nor removes fixtures, so the data files decide which
/// fixtures a floor has: saved copies keep their state up to the number the
/// data places, extra saved copies (a fixture moved elsewhere in the data) go,
/// and data copies the save lacks are added. Saved objects whose template no
/// longer exists go too, since nothing could show or pick them up.
pub fn restore_floor(from_data: &[ObjectInstance], saved: &[ObjectInstance], registry: &ObjectRegistry)
    -> (Vec<ObjectInstance>, Vec<String>)
{
    let is_fixture = |id: &str| registry.get(id).is_some_and(|t| t.category.is_fixture());
    let in_data = |id: &str| from_data.iter().filter(|o| o.template_id == id).count();
    let mut objects = Vec::new();
    let mut dropped = Vec::new();
    let mut kept: HashMap<&str, usize> = HashMap::new();
    for obj in saved {
        let id = obj.template_id.as_str();
        if !registry.contains_key(id) {
            dropped.push(format!("'{id}' (no such template)"));
        } else if is_fixture(id) {
            let n = kept.entry(id).or_default();
            if *n < in_data(id) {
                *n += 1;
                objects.push(obj.clone());
            } else {
                dropped.push(format!("fixture '{id}' (the data no longer places it here)"));
            }
        } else {
            objects.push(obj.clone());
        }
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for obj in from_data.iter().filter(|o| is_fixture(&o.template_id)) {
        let nth = seen.entry(&obj.template_id).or_default();
        *nth += 1;
        if kept.get(obj.template_id.as_str()).copied().unwrap_or(0) < *nth {
            objects.push(obj.clone());
        }
    }
    (objects, dropped)
}

/// The lowest stage an Area may slide back to: the highest `minimum_stage` of its
/// permanent fixtures. A built road is not a floor; roads decay without upkeep.
pub fn fixture_floor(objects: &[ObjectInstance], registry: &ObjectRegistry) -> EvolutionStage {
    objects.iter()
        .filter_map(|o| registry.get(&o.template_id))
        .filter(|t| matches!(t.permanence, Some(FixturePermanence::Permanent)))
        .filter_map(|t| t.minimum_stage)
        .filter(|&s| s != EvolutionStage::Road)
        .max()
        .unwrap_or_default()
}

pub struct World {
    zones:               HashMap<HexCoord, Zone>,
    pub rooms:           HashMap<u32, Room>,
    pub object_registry: ObjectRegistry,
    pub mob_registry:    MobRegistry,
    pub npc_templates:   HashMap<String, npc_template::NpcTemplate>,
    pub world_map:       WorldMap,
    room_id_seq:         AtomicU32,
    mob_id_seq:          AtomicU32,
}

impl Default for World {
    fn default() -> Self { Self::new() }
}

impl World {
    pub fn new() -> Self {
        World {
            zones:           HashMap::new(),
            rooms:           HashMap::new(),
            object_registry: HashMap::new(),
            mob_registry:    HashMap::new(),
            npc_templates:   HashMap::new(),
            world_map:       WorldMap::empty(),
            room_id_seq:     AtomicU32::new(0),
            mob_id_seq:      AtomicU32::new(0),
        }
    }

    pub fn next_room_id(&self) -> u32 {
        self.room_id_seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn seed_room_id_seq(&self, last_issued: u32) {
        self.room_id_seq.store(last_issued, Ordering::Relaxed);
    }

    pub fn next_mob_id(&self) -> u32 {
        self.mob_id_seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Returns the last issued room ID (the value to persist on shutdown).
    pub fn room_id_seq_snapshot(&self) -> u32 {
        self.room_id_seq.load(Ordering::Relaxed)
    }

    // --- Zone / Area API ---

    pub fn add_zone(&mut self, zone: Zone) {
        self.zones.insert(zone.coord, zone);
    }

    pub fn get_zone(&self, coord: HexCoord) -> Option<&Zone> {
        self.zones.get(&coord)
    }

    pub fn get_zone_mut(&mut self, coord: HexCoord) -> Option<&mut Zone> {
        self.zones.get_mut(&coord)
    }

    pub fn get_area(&self, area_ref: AreaRef) -> Option<&Area> {
        self.zones.get(&area_ref.zone)?.get_area(area_ref.area_id)
    }

    pub fn get_area_mut(&mut self, area_ref: AreaRef) -> Option<&mut Area> {
        self.zones.get_mut(&area_ref.zone)?.get_area_mut(area_ref.area_id)
    }

    pub fn zone_coords(&self) -> Vec<HexCoord> {
        let mut coords: Vec<HexCoord> = self.zones.keys().copied().collect();
        coords.sort_by_key(|c| (c.q, c.r));
        coords
    }

    pub fn zones(&self) -> impl Iterator<Item = &Zone> {
        self.zones.values()
    }

    pub fn zones_mut(&mut self) -> impl Iterator<Item = &mut Zone> {
        self.zones.values_mut()
    }

    /// Removes items players dropped at least `max_age` game seconds before
    /// `now`. Quest and bonded items stay, and so does anything holding other
    /// items, so a dropped bag never takes its contents with it. Returns the
    /// ids of what went.
    pub fn decay_dropped(&mut self, now: u64, max_age: u64) -> Vec<String> {
        let registry = &self.object_registry;
        let lasts = |o: &ObjectInstance| {
            let Some(at) = o.dropped_at else { return true };
            let keep = registry.get(&o.template_id).is_none_or(|t| t.is_quest() || t.is_bonded_flag())
                || o.bound_to.is_some() || !o.contents.is_empty();
            keep || now.saturating_sub(at) < max_age
        };
        let mut gone = Vec::new();
        let floors = self.zones.values_mut().flat_map(|z| z.areas_mut().map(|a| &mut a.objects))
            .chain(self.rooms.values_mut().map(|r| &mut r.objects));
        for objects in floors {
            objects.retain(|o| {
                let keep = lasts(o);
                if !keep {
                    gone.push(o.id.clone());
                }
                keep
            });
        }
        gone
    }

    /// Applies every Area stage change due by game time `now`; returns the Areas that changed.
    pub fn update_evolution(&mut self, now: u64, cfg: &evolution::EvolutionConfig)
        -> Vec<(AreaRef, EvolutionStage)>
    {
        let registry = &self.object_registry;
        let mut changed = Vec::new();
        for zone in self.zones.values_mut() {
            let (coord, coherence) = (zone.coord, zone.coherence);
            for area in zone.areas_mut() {
                let floor = fixture_floor(&area.objects, registry);
                if let Some(stage) = area.evolution.update(now, coherence, floor, cfg) {
                    changed.push((AreaRef { zone: coord, area_id: area.id }, stage));
                }
            }
        }
        changed
    }

    pub fn rooms(&self) -> &HashMap<u32, Room> {
        &self.rooms
    }

    pub fn get_zone_name(&self, coord: HexCoord) -> Option<&str> {
        self.zones.get(&coord).map(|z| z.name.as_str())
    }

    // --- Room API ---

    pub fn add_room(&mut self, room: Room) {
        self.rooms.insert(room.id, room);
    }

    pub fn get_room(&self, room_id: u32) -> Option<&Room> {
        self.rooms.get(&room_id)
    }

    pub fn get_room_mut(&mut self, room_id: u32) -> Option<&mut Room> {
        self.rooms.get_mut(&room_id)
    }

    // --- Validation ---

    /// Finds a gateway object in the given area that connects to a room via `dir`.
    /// A gateway object has `connects_to_room` set on its template.
    /// If its `direction` field is set, it only triggers for that direction.
    pub fn find_gateway(&self, area_ref: AreaRef, dir: Direction) -> Option<u32> {
        let area = self.get_area(area_ref)?;
        area.objects.iter().find_map(|obj| {
            let tmpl = self.object_registry.get(&obj.template_id)?;
            let room_id = tmpl.connects_to_room?;
            match tmpl.direction.as_deref() {
                None    => Some(room_id),
                Some(d) => (d.parse::<Direction>().ok()? == dir).then_some(room_id),
            }
        })
    }

    // Checks that all Area exits point to existing Areas,
    // and all Room exits point to existing Rooms or valid FixtureRefs.
    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();

        for coord in self.zone_coords() {
            let zone = self.get_zone(coord).unwrap();
            for area_id in zone.area_ids() {
                let area_ref = AreaRef { zone: coord, area_id };
                let area = self.get_area(area_ref).unwrap();
                for (dir, dest) in &area.exits {
                    if matches!(dir, Direction::Up | Direction::Down) {
                        errors.push(format!(
                            "Area ({},{}) id={} exit {dir}: up and down cannot be walked outdoors",
                            coord.q, coord.r, area_id
                        ));
                    }
                    if self.get_area(*dest).is_none() {
                        errors.push(format!(
                            "Area ({},{}) id={} exit {:?}: points to missing area zone=({},{}) id={}",
                            coord.q, coord.r, area_id, dir,
                            dest.zone.q, dest.zone.r, dest.area_id
                        ));
                    }
                }
                let place = format!("Area ({},{}) id={}", coord.q, coord.r, area_id);
                self.validate_contents(&place, &area.objects, &area.mob_spawns, &mut errors);
                // Up and Down are not walkable outdoors, so such a gateway could never be entered.
                for obj in &area.objects {
                    let Some(tmpl) = self.object_registry.get(&obj.template_id) else { continue };
                    let dir = tmpl.direction.as_deref().and_then(|d| d.parse::<Direction>().ok());
                    if tmpl.connects_to_room.is_some() && matches!(dir, Some(Direction::Up | Direction::Down)) {
                        errors.push(format!(
                            "{place}: gateway '{}' uses '{}', which cannot be walked outdoors",
                            tmpl.id, tmpl.direction.as_deref().unwrap_or_default()
                        ));
                    }
                }
            }
        }

        for room_id in self.rooms.keys() {
            let room = self.get_room(*room_id).unwrap();
            let place = format!("Room {}", room_id);
            if let Some(shop) = &room.shop {
                for tid in &shop.inventory {
                    if !self.object_registry.contains_key(tid) {
                        errors.push(format!("{place} shop: unknown object template '{tid}'"));
                    }
                }
            }
            self.validate_contents(&place, &room.objects, &room.mob_spawns, &mut errors);
            for (dir, dest) in &room.exits {
                match dest {
                    ExitDestination::Room { room_id: target_id } => {
                        let Some(target) = self.get_room(*target_id) else {
                            errors.push(format!(
                                "Room {} exit {:?}: points to missing room {}",
                                room_id, dir, target_id
                            ));
                            continue;
                        };
                        // A way back by any other direction walks players in circles.
                        // No way back at all is allowed: a deliberate one-way drop.
                        let leads_back = |d: &Direction| matches!(target.exits.get(d),
                            Some(ExitDestination::Room { room_id: back }) if back == room_id);
                        let mut back_dirs: Vec<String> = target.exits.keys()
                            .filter(|d| leads_back(d))
                            .map(|d| d.to_string())
                            .collect();
                        if !back_dirs.is_empty() && !leads_back(&dir.opposite()) {
                            back_dirs.sort();
                            errors.push(format!(
                                "Room {} '{}' leads {} to room {} '{}', which leads back {} instead of {}",
                                room_id, room.name, dir, target_id, target.name,
                                back_dirs.join("/"), dir.opposite()
                            ));
                        }
                    }
                    ExitDestination::Fixture(fixture_ref) => {
                        let area_ref = AreaRef { zone: fixture_ref.zone, area_id: fixture_ref.area_id };
                        if let Some(area) = self.get_area(area_ref) {
                            if !area.objects.iter().any(|o| o.template_id == fixture_ref.fixture_id) {
                                errors.push(format!(
                                    "Room {} exit {:?}: fixture '{}' not found in area ({},{}) id={}",
                                    room_id, dir, fixture_ref.fixture_id,
                                    fixture_ref.zone.q, fixture_ref.zone.r, fixture_ref.area_id
                                ));
                            } else {
                                let gate = self.object_registry.get(&fixture_ref.fixture_id);
                                match gate.and_then(|t| t.connects_to_room) {
                                    None => errors.push(format!(
                                        "Room {} exit {:?}: fixture '{}' is not a gateway",
                                        room_id, dir, fixture_ref.fixture_id
                                    )),
                                    // Walking out and back in must return to the same room by
                                    // the opposite way, as with exits between rooms.
                                    Some(inside) if inside != *room_id => errors.push(format!(
                                        "Room {} exit {dir}: gateway '{}' leads into room {inside}, not back here",
                                        room_id, fixture_ref.fixture_id
                                    )),
                                    Some(_) => {
                                        let way_in = gate.and_then(|t| t.direction.as_deref())
                                            .and_then(|d| d.parse::<Direction>().ok());
                                        if way_in.is_some_and(|d| d != dir.opposite()) {
                                            errors.push(format!(
                                                "Room {} exit {dir}: gateway '{}' is entered going {}, not {}",
                                                room_id, fixture_ref.fixture_id,
                                                way_in.map(|d| d.to_string()).unwrap_or_default(), dir.opposite()
                                            ));
                                        }
                                    }
                                }
                            }
                        } else {
                            errors.push(format!(
                                "Room {} exit {:?}: fixture ref points to missing area ({},{}) id={}",
                                room_id, dir,
                                fixture_ref.zone.q, fixture_ref.zone.r, fixture_ref.area_id
                            ));
                        }
                    }
                }
            }
        }

        for npc in self.npc_templates.values() {
            if let Some(shop) = &npc.shop {
                for tid in &shop.inventory {
                    if !self.object_registry.contains_key(tid) {
                        errors.push(format!("NPC '{}' shop: unknown object template '{tid}'", npc.id));
                    }
                }
            }
        }
        // A player has a single locker, so a second kind of personal container
        // would show the same contents.
        let mut personal: Vec<&str> = self.object_registry.values()
            .filter(|t| t.is_personal() && t.is_container())
            .map(|t| t.id.as_str())
            .collect();
        let mut lidless: Vec<&str> = self.object_registry.values()
            .filter(|t| t.is_closeable() && !t.is_container())
            .map(|t| t.id.as_str())
            .collect();
        lidless.sort();
        // Exits, terminals and lockers do not check who has found what yet.
        let mut hidden_fixtures: Vec<&str> = self.object_registry.values()
            .filter(|t| t.is_hidden() && t.category.is_fixture())
            .map(|t| t.id.as_str())
            .collect();
        hidden_fixtures.sort();
        for id in hidden_fixtures {
            errors.push(format!("Template '{id}' is a fixture marked HIDDEN; only items can be hidden for now"));
        }
        for id in lidless {
            errors.push(format!("Template '{id}' is CLOSEABLE but not a container (it has no capacity)"));
        }
        if personal.len() > 1 {
            personal.sort();
            errors.push(format!("Only one personal container template is supported; found {}", personal.join(", ")));
        }


        let mut npcs: Vec<&npc_template::NpcTemplate> = self.npc_templates.values().collect();
        npcs.sort_by(|a, b| a.id.cmp(&b.id));
        for npc in npcs {
            errors.extend(npc.problems());
            if !self.rooms.contains_key(&npc.home_room) {
                errors.push(format!("npc '{}': home_room {} does not exist", npc.id, npc.home_room));
            }
            let (_, problems) = crate::mob::player::Equipment::outfit(&npc.equipment, &self.object_registry);
            errors.extend(problems.into_iter().map(|p| format!("npc '{}': {p}", npc.id)));
        }
        let mut mobs: Vec<&MonsterTemplate> = self.mob_registry.values().collect();
        mobs.sort_by(|a, b| a.id.cmp(&b.id));
        for mob in mobs {
            let (_, problems) = crate::mob::player::Equipment::outfit(&mob.equipment, &self.object_registry);
            errors.extend(problems.into_iter().map(|p| format!("creature '{}': {p}", mob.id)));
            errors.extend(mob.loot_table.iter()
                .filter(|l| !self.object_registry.contains_key(&l.template_id))
                .map(|l| format!("creature '{}': loot '{}' is not an object template", mob.id, l.template_id)));
        }
        errors
    }

    /// Gateways must lead to a real room in a real direction, and spawn lists
    /// must name known creatures, or players get stuck or spawns silently vanish.
    fn validate_contents(&self, place: &str, objects: &[ObjectInstance], mob_spawns: &[String],
                         errors: &mut Vec<String>) {
        for obj in objects {
            let Some(tmpl) = self.object_registry.get(&obj.template_id) else { continue };
            if let Some(room_id) = tmpl.connects_to_room.filter(|&id| self.get_room(id).is_none()) {
                errors.push(format!("{place}: gateway '{}' leads to missing room {room_id}", tmpl.id));
            }
            if let Some(d) = tmpl.direction.as_deref().filter(|d| d.parse::<Direction>().is_err()) {
                errors.push(format!("{place}: '{}' has unknown direction '{d}'", tmpl.id));
            }
        }
        for id in mob_spawns {
            if !self.mob_registry.contains_key(id) {
                errors.push(format!("{place}: spawns unknown mob '{id}'"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn coord(q: i32, r: i32) -> HexCoord { HexCoord::new(q, r) }

    fn make_world() -> World {
        let mut world = World::new();
        let mut zone = Zone::new(coord(0, 0), "Test Zone", "A test zone.");
        zone.add_area(Area {
            id: 1,
            name: "Area One".to_string(),
            description: "First area.".to_string(),
            exits: HashMap::from([
                (Direction::North, AreaRef { zone: coord(0, 0), area_id: 2 }),
            ]),
            ..Area::default()
        });
        zone.add_area(Area {
            id: 2,
            name: "Area Two".to_string(),
            description: "Second area.".to_string(),
            exits: HashMap::from([
                (Direction::South, AreaRef { zone: coord(0, 0), area_id: 1 }),
            ]),
            ..Area::default()
        });
        world.add_zone(zone);
        world
    }

    #[test]
    fn get_existing_area() {
        let w = make_world();
        assert!(w.get_area(AreaRef { zone: coord(0, 0), area_id: 1 }).is_some());
    }

    #[test]
    fn get_missing_area_returns_none() {
        let w = make_world();
        assert!(w.get_area(AreaRef { zone: coord(0, 0), area_id: 99 }).is_none());
    }

    #[test]
    fn get_missing_zone_returns_none() {
        let w = make_world();
        assert!(w.get_area(AreaRef { zone: coord(99, 99), area_id: 1 }).is_none());
    }

    #[test]
    fn zone_coords_are_sorted() {
        let mut world = World::new();
        world.add_zone(Zone::new(coord(3, 0), "C", ""));
        world.add_zone(Zone::new(coord(1, 0), "A", ""));
        world.add_zone(Zone::new(coord(2, 0), "B", ""));
        let coords = world.zone_coords();
        assert_eq!(coords[0], coord(1, 0));
        assert_eq!(coords[1], coord(2, 0));
        assert_eq!(coords[2], coord(3, 0));
    }

    #[test]
    fn restore_floor_adds_fixtures_new_to_the_data() {
        let mut registry = ObjectRegistry::new();
        for (id, category) in [("locker", "structural"), ("note", "data")] {
            let t: ObjectTemplate = serde_json::from_str(&format!(
                r#"{{"id":"{id}","names":["{id}"],"short":"a {id}","room_look":"","description":"","category":"{category}"}}"#
            )).unwrap();
            registry.insert(id.to_string(), t);
        }
        let data = vec![ObjectInstance::new("locker"), ObjectInstance::new("note")];
        let (restored, dropped) = restore_floor(&data, &[], &registry);
        let ids: Vec<&str> = restored.iter().map(|o| o.template_id.as_str()).collect();
        assert_eq!(ids, vec!["locker"], "a taken note stays taken; the new fixture appears");
        assert!(dropped.is_empty());
        let (again, _) = restore_floor(&data, &restored, &registry);
        assert_eq!(again.len(), 1, "a fixture already saved is not doubled");
        let two = vec![ObjectInstance::new("locker"), ObjectInstance::new("locker")];
        assert_eq!(restore_floor(&two, &restored, &registry).0.len(), 2, "a second copy added to the data appears");
    }

    #[test]
    fn restore_floor_drops_moved_fixtures_and_unknown_templates() {
        let mut registry = ObjectRegistry::new();
        for (id, category) in [("locker", "structural"), ("note", "data")] {
            let t: ObjectTemplate = serde_json::from_str(&format!(
                r#"{{"id":"{id}","names":["{id}"],"short":"a {id}","room_look":"","description":"","category":"{category}"}}"#
            )).unwrap();
            registry.insert(id.to_string(), t);
        }
        let mut open_locker = ObjectInstance::new("locker");
        open_locker.state = Some("open".into());
        let saved = vec![open_locker, ObjectInstance::new("locker"), ObjectInstance::new("note"), ObjectInstance::new("gone")];

        let (kept, dropped) = restore_floor(&[ObjectInstance::new("locker")], &saved, &registry);
        let ids: Vec<&str> = kept.iter().map(|o| o.template_id.as_str()).collect();
        assert_eq!(ids, vec!["locker", "note"], "one locker as in the data, the dropped note stays");
        assert_eq!(kept[0].state.as_deref(), Some("open"), "the saved copy keeps its state");
        assert_eq!(dropped.len(), 2, "{dropped:?}");

        let (kept, _) = restore_floor(&[], &saved, &registry);
        assert!(kept.iter().all(|o| o.template_id == "note"), "a locker moved out of this place goes");
    }

    #[test]
    fn validate_allows_only_one_personal_container_template() {
        let mut world = make_world();
        for id in ["locker", "footlocker"] {
            let t: ObjectTemplate = serde_json::from_str(&format!(
                r#"{{"id":"{id}","names":["{id}"],"short":"","room_look":"","description":"","category":"structural",
                    "flags":["PERSONAL"],"capacity":10}}"#)).unwrap();
            world.object_registry.insert(id.to_string(), t);
        }
        let errors = world.validate();
        assert!(errors.iter().any(|e| e.contains("footlocker, locker")), "{errors:?}");
    }

    #[test]
    fn validate_refuses_closeable_non_containers() {
        let mut world = make_world();
        let t: ObjectTemplate = serde_json::from_str(r#"{"id":"rock","names":["rock"],"short":"","room_look":"",
            "description":"","category":"tool","flags":["CLOSEABLE"]}"#).unwrap();
        world.object_registry.insert("rock".into(), t);
        assert!(world.validate().iter().any(|e| e.contains("'rock' is CLOSEABLE but not a container")));
    }

    fn room(id: u32, name: &str, exits: &[(Direction, u32)]) -> Room {
        Room {
            id,
            name:                name.to_string(),
            description:         String::new(),
            breadcrumb_zone:     String::new(),
            breadcrumb_building: String::new(),
            exits:               exits.iter().map(|&(d, r)| (d, ExitDestination::Room { room_id: r })).collect(),
            objects:             vec![],
            mob_spawns:          vec![],
            shop:                None,
            bank:                false,
        }
    }

    fn gate_template(id: &str, room_id: u32, direction: &str) -> ObjectTemplate {
        serde_json::from_value(serde_json::json!({
            "id": id, "names": [id], "short": "a gate", "room_look": "", "description": "",
            "category": "structural", "connects_to_room": room_id, "direction": direction,
        })).unwrap()
    }

    #[test]
    fn validate_refuses_hidden_fixtures() {
        let mut world = make_world();
        let mut gate = gate_template("hatch", 1, "north");
        gate.flags.push(crate::world::object::ObjectFlag::Hidden);
        world.object_registry.insert("hatch".into(), gate);
        assert_eq!(world.validate(), vec!["Template 'hatch' is a fixture marked HIDDEN; only items can be hidden for now".to_string()]);
    }

    #[test]
    fn validate_refuses_up_and_down_between_areas() {
        let mut world = make_world();
        world.get_area_mut(AreaRef { zone: coord(0, 0), area_id: 1 }).unwrap()
            .exits.insert(Direction::Up, AreaRef { zone: coord(0, 0), area_id: 2 });
        let errors = world.validate();
        assert_eq!(errors, vec!["Area (0,0) id=1 exit up: up and down cannot be walked outdoors".to_string()]);
    }

    #[test]
    fn validate_wants_a_building_exit_back_through_its_own_gateway() {
        let mut world = make_world();
        let area = AreaRef { zone: coord(0, 0), area_id: 1 };
        world.object_registry.insert("gate".into(), gate_template("gate", 1, "north"));
        world.get_area_mut(area).unwrap().objects.push(ObjectInstance::new("gate"));
        let out = |dir| room(0, "", &[]).exits.into_iter().chain([(dir, ExitDestination::Fixture(FixtureRef {
            zone: coord(0, 0), area_id: 1, fixture_id: "gate".into() }))]).collect();
        world.add_room(Room { exits: out(Direction::South), ..room(1, "Hall", &[]) });
        assert!(world.validate().is_empty(), "in going north, out going south: {:?}", world.validate());

        world.add_room(Room { exits: out(Direction::East), ..room(1, "Hall", &[]) });
        assert_eq!(world.validate(), vec!["Room 1 exit east: gateway 'gate' is entered going north, not west".to_string()]);

        world.add_room(Room { exits: out(Direction::South), ..room(2, "Annex", &[]) });
        world.add_room(room(1, "Hall", &[]));
        assert_eq!(world.validate(), vec!["Room 2 exit south: gateway 'gate' leads into room 1, not back here".to_string()]);
    }

    #[test]
    fn validate_names_loot_that_is_not_an_object() {
        let mut world = make_world();
        let mob: crate::world::mob_template::MonsterTemplate = serde_json::from_value(serde_json::json!({
            "id": "grazer", "names": ["grazer"], "short": "a grazer", "description": "", "room_look": "",
            "health_min": 5, "health_max": 5,
            "combat": { "attack": 1, "defense": 1, "damage_min": 1, "damage_max": 2, "xp_value": 1 },
            "loot_table": [{ "template_id": "horn", "chance": 50 }],
        })).unwrap();
        world.mob_registry.insert("grazer".into(), mob);
        assert_eq!(world.validate(), vec!["creature 'grazer': loot 'horn' is not an object template".to_string()]);
        assert_eq!(crate::world::mob_gen::missing_loot(&world.object_registry).len(), 9);
    }

    fn exit_errors(world: &World) -> Vec<String> {
        world.validate().into_iter().filter(|e| e.contains("leads back")).collect()
    }

    #[test]
    fn validate_refuses_an_exit_that_comes_back_another_way() {
        let mut world = make_world();
        world.add_room(room(1, "Bay", &[(Direction::East, 2)]));
        world.add_room(room(2, "Corridor", &[(Direction::North, 1)]));
        let errors = exit_errors(&world);
        assert!(errors.contains(&"Room 1 'Bay' leads east to room 2 'Corridor', which leads back north instead of west".to_string()),
            "{errors:?}");
        assert_eq!(errors.len(), 2, "both ends are reported: {errors:?}");
    }

    #[test]
    fn validate_accepts_matching_pairs_and_one_way_drops() {
        let mut world = make_world();
        world.add_room(room(1, "Bay", &[(Direction::East, 2), (Direction::Down, 3)]));
        world.add_room(room(2, "Corridor", &[(Direction::West, 1)]));
        world.add_room(room(3, "Pit", &[]));
        assert!(exit_errors(&world).is_empty(), "{:?}", exit_errors(&world));
    }

    #[test]
    fn every_direction_has_its_opposite() {
        for d in ["north", "south", "east", "west", "up", "down", "northeast", "northwest", "southeast", "southwest"] {
            let dir: Direction = d.parse().unwrap();
            assert_eq!(dir.opposite().opposite(), dir);
            assert_ne!(dir.opposite(), dir);
        }
    }

    #[test]
    fn validate_clean_world_returns_no_errors() {
        assert!(make_world().validate().is_empty());
    }

    #[test]
    fn next_room_id_starts_above_zero() {
        let world = World::new();
        let id = world.next_room_id();
        assert!(id >= 1, "first id should be at least 1, got {id}");
    }

    #[test]
    fn next_room_id_increments() {
        let world = World::new();
        let a = world.next_room_id();
        let b = world.next_room_id();
        assert_eq!(b, a + 1);
    }

    #[test]
    fn seed_room_id_seq_respected() {
        let world = World::new();
        world.seed_room_id_seq(100);
        assert_eq!(world.next_room_id(), 101);
    }

    #[test]
    fn validate_detects_dead_area_exit() {
        let mut world = World::new();
        let mut zone = Zone::new(coord(0, 0), "Zone", "");
        zone.add_area(Area {
            id: 1,
            name: "Area".to_string(),
            exits: HashMap::from([
                (Direction::North, AreaRef { zone: coord(0, 0), area_id: 999 }),
            ]),
            ..Area::default()
        });
        world.add_zone(zone);
        assert!(!world.validate().is_empty());
    }
}
