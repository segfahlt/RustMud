use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Deserialize;

use super::area::Area;
use super::hex::{AreaRef, EvolutionStage, ExitDestination, HexCoord};
use super::mob_template::MonsterTemplate;
use super::object::{
    Volume, FixturePermanence, Material, ObjectInstance, ObjectTemplate, Weight,
};
use super::room::{Direction, Room};
use super::{World, WorldMap, Zone};

// --- File format structs ---
// Public so the schema binary can generate JSON Schema from them.

/// Minimal object reference in a zone/building file: spawns one instance of the named template.
#[derive(Deserialize, JsonSchema)]
pub struct ObjectSpawnFile {
    pub template_id: String,
}

/// Mob spawn entry in a zone/building file: spawns one instance of the named mob template.
#[derive(Deserialize, JsonSchema)]
pub struct MobSpawnFile {
    pub template_id: String,
}

/// Inline fixture definition. The loader auto-registers an ObjectTemplate for each
/// fixture and spawns one ObjectInstance into the containing room or area.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FixtureFile {
    pub id:       String,
    pub names:    Vec<String>,
    /// The name players see, e.g. "a large data terminal"; heads `examine`
    /// output and inventory lists like any item's short name.
    pub short:    String,
    pub category: super::object::ObjectCategory,
    #[serde(default)]
    pub state_lines: Option<HashMap<String, String>>,
    /// Shown on `examine <fixture>`. Becomes ObjectTemplate.description.
    pub examine:  String,
    /// The quick glance shown on `look <fixture>`.
    #[serde(default)]
    pub look:     Option<String>,
    #[serde(default)]
    pub read:     Option<String>,
    #[serde(default)]
    pub permanence: FixturePermanence,
    #[serde(default)]
    pub minimum_stage: Option<EvolutionStage>,
    #[serde(default)]
    pub connects_to_room: Option<u32>,
    #[serde(default)]
    pub direction: Option<String>,
    #[serde(default)]
    pub coherence_driven: bool,
    #[serde(default)]
    pub persist_state: bool,
}

impl FixtureFile {
    fn into_template(self) -> ObjectTemplate {
        ObjectTemplate {
            id:          self.id,
            names:       self.names,
            short:       self.short,
            room_look:   String::new(),
            description: self.examine,
            look:        self.look,
            read:        self.read,
            category:    self.category,
            weight:      Weight::default(),
            volume:      Volume::default(),
            material:    Material::default(),
            flags:       vec![],
            value:       0,
            equip_slot:      None,
            health_restore:  0,
            consume_message: None, treatment: None, study: None, teaches: None,
            capacity:        0,
            state_lines:      self.state_lines,
            permanence:       Some(self.permanence),
            minimum_stage:    self.minimum_stage,
            connects_to_room: self.connects_to_room,
            direction:        self.direction,
            coherence_driven: self.coherence_driven,
            persist_state:    self.persist_state,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaFile {
    pub id: u32,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub exits: HashMap<String, AreaRef>,
    #[serde(default)]
    pub fixtures: Vec<FixtureFile>,
    #[serde(default)]
    pub objects: Vec<ObjectSpawnFile>,
    #[serde(default)]
    pub mobs: Vec<MobSpawnFile>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoneFile {
    pub q:            i32,
    pub r:            i32,
    pub name:         String,
    pub description:  String,
    #[serde(default)]
    pub biome_origin: String,
    #[serde(default = "default_coherence")]
    pub coherence:    u8,
    #[serde(default = "default_radius")]
    pub radius_steps: u8,
    /// What species can spawn in this zone (the ecology engine decides where).
    #[serde(default)]
    pub spawn_pool: Vec<super::zone::ZoneSpawn>,
    /// Optional zone carrying capacity; defaults to `areas.len().max(1) * 3`.
    #[serde(default)]
    pub carrying_capacity: Option<u32>,
    pub areas:        Vec<AreaFile>,
    #[serde(default)]
    pub object_templates: Vec<ObjectTemplate>,
    #[serde(default)]
    pub mob_templates: Vec<MonsterTemplate>,
}

fn default_coherence() -> u8 { 50 }
fn default_radius() -> u8 { 1 }

// --- Building file format (data/buildings/*.json) ---

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomFile {
    pub id:          u32,
    pub name:        String,
    pub description: String,
    #[serde(default)]
    pub breadcrumb_zone:     String,
    #[serde(default)]
    pub breadcrumb_building: String,
    #[serde(default)]
    pub exits:    HashMap<String, ExitDestination>,
    #[serde(default)]
    pub fixtures: Vec<FixtureFile>,
    #[serde(default)]
    pub objects:  Vec<ObjectSpawnFile>,
    #[serde(default)]
    pub mobs:     Vec<MobSpawnFile>,
    #[serde(default)]
    pub shop:     Option<crate::world::Shop>,
    #[serde(default)]
    pub bank:     bool,
}

/// A file in `data/objects/`: object templates that belong to no one place,
/// such as clothing and gear sold or worn anywhere.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectFile {
    pub object_templates: Vec<ObjectTemplate>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildingFile {
    pub id:                  String,
    pub name:                String,
    pub breadcrumb_zone:     String,
    pub breadcrumb_building: String,
    pub rooms:               Vec<RoomFile>,
    #[serde(default)]
    pub object_templates:    Vec<ObjectTemplate>,
    #[serde(default)]
    pub mob_templates:       Vec<MonsterTemplate>,
}

// --- LoadError ---

#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    Json { path: PathBuf, source: serde_json::Error },
    UnknownDirection { path: PathBuf, area_id: u32, direction: String },
    UnknownRoomDirection { path: PathBuf, room_id: u32, direction: String },
    UnknownTemplate { path: PathBuf, area_id: u32, template_id: String },
    DuplicateRoom { path: PathBuf, room_id: u32 },
    /// A zone, area or template id defined twice; the later one would silently replace the first.
    Duplicate { path: PathBuf, what: String },
    InvalidWorld(Vec<String>),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "IO error: {}", e),
            LoadError::Json { path, source } => {
                write!(f, "JSON error in {}: {}", path.display(), source)
            }
            LoadError::UnknownDirection { path, area_id, direction } => {
                write!(f, "In {}: area {}: unknown direction '{}'",
                    path.display(), area_id, direction)
            }
            LoadError::UnknownRoomDirection { path, room_id, direction } => {
                write!(f, "In {}: room {}: unknown direction '{}'",
                    path.display(), room_id, direction)
            }
            LoadError::UnknownTemplate { path, area_id, template_id } => {
                write!(f, "In {}: area {}: unknown template '{}'",
                    path.display(), area_id, template_id)
            }
            LoadError::DuplicateRoom { path, room_id } => {
                write!(f, "In {}: room id {} already registered", path.display(), room_id)
            }
            LoadError::Duplicate { path, what } => {
                write!(f, "In {}: {} is already defined", path.display(), what)
            }
            LoadError::InvalidWorld(errors) => {
                write!(f, "World validation failed:\n  {}", errors.join("\n  "))
            }
        }
    }
}

impl From<io::Error> for LoadError {
    fn from(e: io::Error) -> Self {
        LoadError::Io(e)
    }
}

// --- Public API ---

pub fn load_world(data_dir: &Path) -> Result<World, LoadError> {
    let mut world = World::new();

    // Shared templates first: zones and buildings check their objects as they load.
    for path in json_files(&data_dir.join("objects"))? {
        let content = fs::read_to_string(&path)?;
        let file: ObjectFile = serde_json::from_str(&content)
            .map_err(|e| LoadError::Json { path: path.clone(), source: e })?;
        for tmpl in file.object_templates {
            insert_unique(&mut world.object_registry, tmpl.id.clone(), tmpl, &path, "object template")?;
        }
    }

    let zones_dir = data_dir.join("zones");
    let mut zone_paths: Vec<PathBuf> = fs::read_dir(&zones_dir)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|p| p.extension().map_or(false, |ext| ext == "json"))
        .collect();
    zone_paths.sort();
    for path in zone_paths {
        load_zone_into(&path, &mut world)?;
    }

    let buildings_dir = data_dir.join("buildings");
    if buildings_dir.exists() {
        let mut building_paths: Vec<PathBuf> = fs::read_dir(&buildings_dir)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|p| p.extension().map_or(false, |ext| ext == "json"))
            .collect();
        building_paths.sort();
        for path in building_paths {
            load_building_into(&path, &mut world)?;
        }
    }

    for path in json_files(&data_dir.join("npcs"))? {
        let content = fs::read_to_string(&path)?;
        let npc: crate::world::npc_template::NpcTemplate = serde_json::from_str(&content)
            .map_err(|e| LoadError::Json { path: path.clone(), source: e })?;
        insert_unique(&mut world.npc_templates, npc.id.clone(), npc, &path, "npc")?;
    }

    world.world_map = load_worldmap(data_dir);

    let errors = world.validate();
    if !errors.is_empty() {
        return Err(LoadError::InvalidWorld(errors));
    }

    // Seed the room ID sequence above the highest statically assigned room ID.
    let max_static = world.rooms.keys().copied().max().unwrap_or(0);
    let file_val: u32 = fs::read_to_string(data_dir.join("state").join("last_room_id"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    world.seed_room_id_seq(max_static.max(file_val));

    Ok(world)
}

/// Writes the current room ID sequence counter to `data/state/last_room_id`.
/// Call on every graceful shutdown so dynamic IDs remain unique across restarts.
pub fn flush_room_id_sequence(data_dir: &Path, world: &World) -> io::Result<()> {
    let path = data_dir.join("state").join("last_room_id");
    let text = format!("{}\n", world.room_id_seq_snapshot());
    // Skip the write when nothing changed: autosave runs often and the value rarely moves.
    if fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
        return Ok(());
    }
    crate::persist::write_atomic(&path, &text)
}

pub fn load_worldmap(data_dir: &Path) -> WorldMap {
    let path = data_dir.join("world").join("map.txt");
    match fs::read_to_string(&path) {
        Ok(content) => WorldMap::from_rows(content.lines().map(String::from).collect()),
        Err(_)      => WorldMap::empty(),
    }
}

// --- Private helpers ---

/// The `.json` files in `dir`, sorted; none when the directory is absent.
fn json_files(dir: &Path) -> Result<Vec<PathBuf>, LoadError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    Ok(paths)
}

fn insert_unique<T>(map: &mut HashMap<String, T>, id: String, value: T, path: &Path, kind: &str)
    -> Result<(), LoadError>
{
    if map.contains_key(&id) {
        return Err(LoadError::Duplicate { path: path.to_path_buf(), what: format!("{kind} '{id}'") });
    }
    map.insert(id, value);
    Ok(())
}

fn load_zone_into(path: &Path, world: &mut World) -> Result<(), LoadError> {
    let content = fs::read_to_string(path)?;
    let zone_file: ZoneFile = serde_json::from_str(&content)
        .map_err(|e| LoadError::Json { path: path.to_path_buf(), source: e })?;

    for tmpl in zone_file.object_templates {
        insert_unique(&mut world.object_registry, tmpl.id.clone(), tmpl, path, "object template")?;
    }
    for tmpl in zone_file.mob_templates {
        insert_unique(&mut world.mob_registry, tmpl.id.clone(), tmpl, path, "mob template")?;
    }

    let coord = HexCoord::new(zone_file.q, zone_file.r);
    if world.get_zone(coord).is_some() {
        return Err(LoadError::Duplicate {
            path: path.to_path_buf(),
            what: format!("zone ({},{})", coord.q, coord.r),
        });
    }
    let mut zone = Zone::new(coord, zone_file.name, zone_file.description);
    zone.biome_origin      = zone_file.biome_origin;
    zone.coherence         = zone_file.coherence;
    zone.radius_steps      = zone_file.radius_steps;
    zone.spawn_pool        = zone_file.spawn_pool;
    zone.carrying_capacity = zone_file.carrying_capacity;

    for area_file in zone_file.areas {
        let area_id = area_file.id;
        if zone.get_area(area_id).is_some() {
            return Err(LoadError::Duplicate { path: path.to_path_buf(), what: format!("area id {area_id}") });
        }
        let mut exits = HashMap::new();

        for (dir_str, area_ref) in area_file.exits {
            let dir = dir_str.parse::<Direction>().map_err(|_| LoadError::UnknownDirection {
                path: path.to_path_buf(),
                area_id,
                direction: dir_str,
            })?;
            exits.insert(dir, area_ref);
        }

        let mut objects = Vec::new();

        for fixture in area_file.fixtures {
            let template_id = fixture.id.clone();
            let tmpl = fixture.into_template();
            insert_unique(&mut world.object_registry, template_id.clone(), tmpl, path, "fixture")?;
            objects.push(ObjectInstance::new(template_id));
        }

        for spawn in area_file.objects {
            if !world.object_registry.contains_key(&spawn.template_id) {
                return Err(LoadError::UnknownTemplate {
                    path: path.to_path_buf(),
                    area_id,
                    template_id: spawn.template_id,
                });
            }
            objects.push(ObjectInstance::new(spawn.template_id));
        }

        let mob_spawns: Vec<String> = area_file.mobs.into_iter()
            .map(|m| m.template_id)
            .collect();

        zone.add_area(Area {
            id: area_id,
            name: area_file.name,
            description: area_file.description,
            exits,
            objects,
            mob_spawns,
            ..Area::default()
        });
    }

    world.add_zone(zone);
    Ok(())
}

fn load_building_into(path: &Path, world: &mut World) -> Result<(), LoadError> {
    let content = fs::read_to_string(path)?;
    let building: BuildingFile = serde_json::from_str(&content)
        .map_err(|e| LoadError::Json { path: path.to_path_buf(), source: e })?;

    for tmpl in building.object_templates {
        insert_unique(&mut world.object_registry, tmpl.id.clone(), tmpl, path, "object template")?;
    }
    for tmpl in building.mob_templates {
        insert_unique(&mut world.mob_registry, tmpl.id.clone(), tmpl, path, "mob template")?;
    }

    for room_file in building.rooms {
        let room_id = room_file.id;
        if world.rooms.contains_key(&room_id) {
            return Err(LoadError::DuplicateRoom { path: path.to_path_buf(), room_id });
        }

        let mut exits = HashMap::new();
        for (dir_str, dest) in room_file.exits {
            let dir = dir_str.parse::<Direction>().map_err(|_| LoadError::UnknownRoomDirection {
                path: path.to_path_buf(),
                room_id,
                direction: dir_str,
            })?;
            exits.insert(dir, dest);
        }

        let mut objects = Vec::new();

        for fixture in room_file.fixtures {
            let template_id = fixture.id.clone();
            let tmpl = fixture.into_template();
            insert_unique(&mut world.object_registry, template_id.clone(), tmpl, path, "fixture")?;
            objects.push(ObjectInstance::new(template_id));
        }

        for spawn in room_file.objects {
            if !world.object_registry.contains_key(&spawn.template_id) {
                return Err(LoadError::UnknownTemplate {
                    path: path.to_path_buf(),
                    area_id: room_id,
                    template_id: spawn.template_id,
                });
            }
            objects.push(ObjectInstance::new(spawn.template_id));
        }

        let mob_spawns: Vec<String> = room_file.mobs.into_iter()
            .map(|m| m.template_id)
            .collect();

        let zone_label = if room_file.breadcrumb_zone.is_empty() {
            building.breadcrumb_zone.clone()
        } else {
            room_file.breadcrumb_zone
        };
        let bldg_label = if room_file.breadcrumb_building.is_empty() {
            building.breadcrumb_building.clone()
        } else {
            room_file.breadcrumb_building
        };

        world.add_room(Room {
            id: room_id,
            name: room_file.name,
            description: room_file.description,
            breadcrumb_zone: zone_label,
            breadcrumb_building: bldg_label,
            exits,
            objects,
            mob_spawns,
            shop: room_file.shop,
            bank: room_file.bank,
        });
    }

    Ok(())
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn deserialize_minimal_zone() {
        let json = r#"{ "q": 0, "r": 0, "name": "Z", "description": "D", "areas": [] }"#;
        let zf: ZoneFile = serde_json::from_str(json).unwrap();
        assert_eq!(zf.q, 0);
        assert_eq!(zf.r, 0);
        assert_eq!(zf.name, "Z");
        assert!(zf.areas.is_empty());
        assert!(zf.object_templates.is_empty());
    }

    #[test]
    fn deserialize_area_with_exits() {
        let json = r#"{
            "id": 1, "name": "R", "description": "D",
            "exits": { "north": { "zone": { "q": 0, "r": 0 }, "area_id": 2 } }
        }"#;
        let af: AreaFile = serde_json::from_str(json).unwrap();
        let dest = af.exits.get("north").unwrap();
        assert_eq!(dest.zone.q, 0);
        assert_eq!(dest.zone.r, 0);
        assert_eq!(dest.area_id, 2);
    }

    #[test]
    fn deserialize_area_missing_exits_defaults_to_empty() {
        let json = r#"{ "id": 1, "name": "Dead End", "description": "." }"#;
        let af: AreaFile = serde_json::from_str(json).unwrap();
        assert!(af.exits.is_empty());
    }

    #[test]
    fn fixture_converts_to_template_and_spawns_instance() {
        let json = r#"{
            "id": "test_gate",
            "names": ["gate", "test gate"],
            "short": "a test gate",
            "category": "structural",
            "state_lines": { "default": "A gate stands here." },
            "examine": "A solid gate.",
            "permanence": "permanent"
        }"#;
        let ff: FixtureFile = serde_json::from_str(json).unwrap();
        let tmpl = ff.into_template();
        assert_eq!(tmpl.id, "test_gate");
        assert!(tmpl.category.is_fixture());
        assert!(tmpl.state_lines.is_some());
        assert_eq!(tmpl.description, "A solid gate.");
        assert_eq!(tmpl.short, "a test gate");
    }

    fn scratch_data(name: &str, zones: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustmud_loader_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("zones")).unwrap();
        for (file, json) in zones {
            fs::write(dir.join("zones").join(file), json).unwrap();
        }
        dir
    }

    fn load_error(name: &str, zones: &[(&str, &str)]) -> String {
        let dir = scratch_data(name, zones);
        let result = load_world(&dir);
        fs::remove_dir_all(&dir).unwrap();
        match result {
            Ok(_)  => panic!("expected a load error"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn zones_can_place_shared_objects() {
        let z = r#"{ "q": 0, "r": 0, "name": "Z", "description": "D",
            "areas": [ { "id": 1, "name": "A", "description": ".", "objects": [{ "template_id": "pack" }] } ] }"#;
        let dir = scratch_data("shared_objects", &[("a.json", z)]);
        fs::create_dir_all(dir.join("objects")).unwrap();
        fs::write(dir.join("objects").join("gear.json"), r#"{ "object_templates": [
            { "id": "pack", "names": ["pack"], "short": "a pack", "room_look": "A pack lies here.",
              "description": "A pack.", "category": "container", "capacity": 4, "equip_slot": "back" } ] }"#).unwrap();
        let result = load_world(&dir);
        fs::remove_dir_all(&dir).unwrap();
        let world = result.expect("objects load before the zones that use them");
        assert!(world.object_registry.contains_key("pack"));
    }

    #[test]
    fn duplicate_zone_coordinates_are_rejected() {
        let z = r#"{ "q": 0, "r": 0, "name": "Z", "description": "D", "areas": [] }"#;
        let err = load_error("dup_zone", &[("a.json", z), ("b.json", z)]);
        assert!(err.contains("zone (0,0) is already defined"), "{err}");
    }

    #[test]
    fn duplicate_area_ids_are_rejected() {
        let z = r#"{ "q": 0, "r": 0, "name": "Z", "description": "D", "areas": [
            { "id": 1, "name": "A", "description": "." },
            { "id": 1, "name": "B", "description": "." } ] }"#;
        let err = load_error("dup_area", &[("a.json", z)]);
        assert!(err.contains("area id 1 is already defined"), "{err}");
    }

    #[test]
    fn duplicate_fixture_ids_across_files_are_rejected() {
        let fixture = r#"{ "id": "door", "names": ["door"], "short": "a door", "category": "structural",
                           "state_lines": { "default": "A door." }, "examine": "A door." }"#;
        let a = format!(r#"{{ "q": 0, "r": 0, "name": "A", "description": "D",
            "areas": [ {{ "id": 1, "name": "A", "description": ".", "fixtures": [{fixture}] }} ] }}"#);
        let b = format!(r#"{{ "q": 1, "r": 0, "name": "B", "description": "D",
            "areas": [ {{ "id": 1, "name": "B", "description": ".", "fixtures": [{fixture}] }} ] }}"#);
        let err = load_error("dup_fixture", &[("a.json", &a), ("b.json", &b)]);
        assert!(err.contains("fixture 'door' is already defined"), "{err}");
    }

    #[test]
    fn a_misspelled_key_in_a_world_file_is_an_error() {
        let z = r#"{ "q": 0, "r": 0, "name": "Z", "description": "D",
            "areas": [ { "id": 1, "name": "A", "description": ".", "exit": { "north": 2 } } ] }"#;
        let err = load_error("misspelled_key", &[("a.json", z)]);
        assert!(err.contains("unknown field `exit`"), "{err}");
    }

    #[test]
    fn load_world_succeeds_and_passes_validation() {
        let world = load_world(Path::new("data")).expect("world should load from data/");
        assert!(world.get_room(1).is_some(),  "Cryo-Bay (room 1) should exist");
        assert!(world.get_room(5).is_some(),  "Harbor Dock (room 5) should exist");
        assert!(world.get_room(10).is_some(), "South Gate — Interior (room 10) should exist");
        assert!(world.get_room(20).is_some(), "North Gate (room 20) should exist");
        assert!(world.validate().is_empty(), "loaded world should be valid");
        assert_eq!(crate::world::mob_gen::missing_loot(&world.object_registry), Vec::<String>::new());
    }
}
