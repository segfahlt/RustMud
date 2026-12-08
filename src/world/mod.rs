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
pub use mob_template::{CombatStats, DamageType, FoodChainTier, LootEntry, MobRegistry, MonsterTemplate};
pub use object::{FixturePermanence, ObjectInstance, ObjectRegistry, ObjectTemplate};
pub use room::{Direction, Room};
pub use worldmap::WorldMap;
pub use zone::Zone;

/// Floor objects after a restart: the saved objects, plus any fixture in the
/// data files that the save lacks. Play never removes a fixture, so a missing
/// one was added to the data after the save was written.
pub fn restore_floor(from_data: &[ObjectInstance], saved: &[ObjectInstance], registry: &ObjectRegistry) -> Vec<ObjectInstance> {
    let mut objects = saved.to_vec();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for obj in from_data {
        let is_fixture = registry.get(&obj.template_id).is_some_and(|t| t.category.is_fixture());
        if !is_fixture {
            continue;
        }
        let nth = seen.entry(&obj.template_id).or_default();
        *nth += 1;
        // The nth copy in the data is new if the save has fewer than n.
        if saved.iter().filter(|s| s.template_id == obj.template_id).count() < *nth {
            objects.push(obj.clone());
        }
    }
    objects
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
                            } else if self.object_registry.get(&fixture_ref.fixture_id)
                                .and_then(|t| t.connects_to_room).is_none()
                            {
                                errors.push(format!(
                                    "Room {} exit {:?}: fixture '{}' is not a gateway",
                                    room_id, dir, fixture_ref.fixture_id
                                ));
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
        let restored = restore_floor(&data, &[], &registry);
        let ids: Vec<&str> = restored.iter().map(|o| o.template_id.as_str()).collect();
        assert_eq!(ids, vec!["locker"], "a taken note stays taken; the new fixture appears");
        let again = restore_floor(&data, &restored, &registry);
        assert_eq!(again.len(), 1, "a fixture already saved is not doubled");
        let two = vec![ObjectInstance::new("locker"), ObjectInstance::new("locker")];
        assert_eq!(restore_floor(&two, &restored, &registry).len(), 2, "a second copy added to the data appears");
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
        }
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
