use std::collections::HashMap;

use rand::SeedableRng;
use rand::rngs::StdRng;

use crate::commands::{help_text, Command, OHelpQuery};
use crate::creation::CreationConfig;
use crate::clock::{describe_time, format_game_time, unix_ms_now, GameClock, TimeConfig};
use crate::faction::Faction;
use crate::pager;
use crate::events::Route;
use crate::world::object::{best_match, Bulk, EquipSlot, Material, ObjectCategory, ObjectFlag, ObjectTemplate, Weight};
use crate::world::AreaRef;
use crate::mob::{MobCore, MonsterInstance, Player};
use crate::world::MonsterTemplate;
use crate::color::escape_player_text;
use crate::persist::{CharacterSave, WorldSave};
use crate::world::{Area, Direction, ExitDestination, HexCoord, ObjectInstance, ObjectRegistry, PlayerLocation, World};
use crate::world::mob_gen;
use crate::world::evolution::stage_line;
use crate::world::fixture_floor;

/// Most messages kept for a player while they edit; later ones are dropped.
const MAX_HELD: usize = 100;

pub struct GameState {
    pub world:    World,
    pub players:  HashMap<u32, Player>,
    pub monsters: HashMap<u32, MonsterInstance>,
    /// Procedurally generated templates — persisted via WorldSave on shutdown.
    pub generated_mob_templates: HashMap<String, MonsterTemplate>,
    /// Messages queued for clients other than the acting player (comms channels,
    /// future room-broadcast events). Drained and sent by the connection layer
    /// after each `execute()` call.
    pub outbox: Vec<(u32, String)>,
    pub clock:    GameClock,
    pub time_cfg: TimeConfig,
    /// Window size each client reported (width, height), by client id.
    pub reported_windows: HashMap<u32, (u16, u16)>,
    /// Output still waiting behind a --More-- prompt, by client id.
    pub more: HashMap<u32, String>,
    pub creation: CreationConfig,
    /// GMCP messages (client, message, JSON data) waiting to go out, such as `Room.WrongDir`.
    pub gmcp_out: crate::gmcp::Out,
    /// What each client was last sent over GMCP, so only changes go out.
    pub gmcp_views: HashMap<u32, crate::gmcp::View>,
    /// Clients whose connection asked for GMCP; nothing is built for the rest.
    pub gmcp_clients: std::collections::HashSet<u32>,
    pub ai: crate::ai::AiConfig,
    /// AI calls waiting for the main loop to start them.
    pub ai_queue: Vec<crate::ai::AiRequest>,
    /// Characters with an AI call in flight; at most one each.
    pub ai_busy: std::collections::HashSet<String>,
    /// `describe` proposals waiting for accept, retry or cancel, by character id.
    pub proposals: HashMap<String, crate::describe::Proposal>,
    /// When each character last asked for descriptions (unix ms), for the rate limit.
    pub describe_times: HashMap<String, Vec<u64>>,
    /// Players typing facts line by line for `describe edit`, with the lines so far.
    pub editing: HashMap<u32, Vec<String>>,
    /// Messages for players who are editing, delivered when they finish.
    pub held: HashMap<u32, Vec<String>>,
    pub events: crate::events::Events,
    /// Where each NPC is, sorted by id.
    pub npcs: Vec<crate::npcs::NpcInstance>,
}

impl GameState {
    pub fn new(world: World) -> Self {
        let mut state = GameState {
            world,
            players:  HashMap::new(),
            monsters: HashMap::new(),
            generated_mob_templates: HashMap::new(),
            outbox: Vec::new(),
            clock:    GameClock::start(unix_ms_now(), TimeConfig::default().real_minutes_per_game_day),
            time_cfg: TimeConfig::default(),
            reported_windows: HashMap::new(),
            more: HashMap::new(),
            creation: CreationConfig::default(),
            gmcp_out: Vec::new(),
            gmcp_views: HashMap::new(),
            gmcp_clients: std::collections::HashSet::new(),
            ai: crate::ai::AiConfig::default(),
            ai_queue: Vec::new(),
            ai_busy: std::collections::HashSet::new(),
            proposals: HashMap::new(),
            describe_times: HashMap::new(),
            editing: HashMap::new(),
            held: HashMap::new(),
            events: crate::events::Events::standard(),
            npcs: Vec::new(),
        };
        state.spawn_initial_mobs();
        crate::npcs::place_all(&mut state);
        state
    }

    /// Destroys every item bound to a deleted character: on floors and in fixtures
    /// everywhere, and anything online players carry, at any depth in containers.
    pub fn remove_bound(&mut self, owner: &str) -> usize {
        use crate::world::object::remove_bound;
        let mut removed = 0;
        for room in self.world.rooms.values_mut() {
            removed += remove_bound(&mut room.objects, owner);
        }
        for zone in self.world.zones_mut() {
            for area in zone.areas_mut() {
                removed += remove_bound(&mut area.objects, owner);
            }
        }
        for player in self.players.values_mut() {
            removed += remove_bound(&mut player.inventory, owner)
                + remove_bound(&mut player.locker, owner)
                + player.equipment.remove_bound(owner);
        }
        removed
    }

    /// Every GMCP message due: each player's changes since they were last sent
    /// (moves, logins, teleports, items, vitals alike), then anything queued.
    pub fn take_gmcp(&mut self) -> crate::gmcp::Out {
        let mut out = Vec::new();
        let mut views = std::mem::take(&mut self.gmcp_views);
        let mut ids: Vec<u32> = self.players.keys().copied().filter(|id| self.gmcp_clients.contains(id)).collect();
        ids.sort();
        for id in ids {
            crate::gmcp::update(self, id, views.entry(id).or_default(), &mut out);
        }
        views.retain(|id, _| self.players.contains_key(id) && self.gmcp_clients.contains(id));
        self.gmcp_views = views;
        out.extend(self.gmcp_out.drain(..).filter(|(id, _, _)| self.gmcp_clients.contains(id)));
        out
    }

    /// Answers a GMCP request from a client, such as `Char.Items.Inv`.
    pub fn gmcp_request(&mut self, client_id: u32, message: &str, data: &str) {
        let mut out = Vec::new();
        let mut view = self.gmcp_views.remove(&client_id).unwrap_or_default();
        crate::gmcp::request(self, client_id, message, data, &mut view, &mut out);
        if self.players.contains_key(&client_id) {
            self.gmcp_views.insert(client_id, view);
        }
        self.gmcp_out.append(&mut out);
    }

    /// Queues one chat line for a listener's GMCP chat window.
    pub(crate) fn chat_gmcp(&mut self, to: u32, channel: &str, talker: &str, line: &str) {
        if !self.gmcp_clients.contains(&to) {
            return;
        }
        crate::gmcp::chat(&mut self.gmcp_out, to, channel, talker, line);
    }

    /// `Room.Info` in the shape client mappers read (IRE / Aardwolf style):
    /// `num` identifies the place, `exits` maps each direction to the `num` it leads to.
    pub fn room_info(&self, loc: PlayerLocation) -> Option<serde_json::Value> {
        let mut exits = serde_json::Map::new();
        let (name, zone, terrain, desc) = match loc {
            PlayerLocation::Room { room_id } => {
                let room = self.world.get_room(room_id)?;
                for (dir, dest) in &room.exits {
                    let to = match dest {
                        ExitDestination::Room { room_id } => PlayerLocation::room(*room_id),
                        ExitDestination::Fixture(f) => PlayerLocation::area(f.zone, f.area_id),
                    };
                    exits.insert(dir.to_string(), gmcp_place_id(to));
                }
                (room.name.clone(), room.breadcrumb_zone.clone(), Some("inside"), room.description.clone())
            }
            PlayerLocation::Area { zone_q, zone_r, area_id } => {
                let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
                let area = self.world.get_area(area_ref)?;
                for (dir, to) in area_exits(&self.world, area_ref) {
                    exits.insert(dir.to_string(), gmcp_place_id(to));
                }
                let zone = self.world.get_zone_name(area_ref.zone).unwrap_or_default().to_string();
                let mut desc = area.description.clone();
                if let Some(line) = crate::world::evolution::stage_line(area.evolution.stage) {
                    desc.push(' ');
                    desc.push_str(line);
                }
                (area.name.clone(), zone, None, desc)
            }
        };
        // `zone` is what Smudgy reads, `area` what IRE and Mudlet read; `desc` is an
        // extension for clients and scripts that store descriptions on the map.
        let mut info = serde_json::json!({
            "num":   gmcp_place_id(loc),
            "name":  crate::color::colorize(&name, false),
            "zone":  zone,
            "area":  zone,
            "desc":  crate::color::colorize(&desc, false),
            "exits": exits,
        });
        if let Some(terrain) = terrain {
            info["terrain"] = terrain.into();
        }
        Some(info)
    }

    pub fn tick(&mut self) -> Vec<(AreaRef, crate::world::EvolutionStage)> {
        self.clock.observe(unix_ms_now());
        let now = self.clock.now();
        self.world.update_evolution(now, &self.time_cfg.evolution)
    }

    pub(crate) fn push_outbox(&mut self, client_id: u32, text: String) {
        self.outbox.push((client_id, text));
    }

    /// Drains and returns all messages queued for delivery to clients other
    /// than the acting player. Called by the connection layer after execute().
    pub fn take_outbox(&mut self) -> Vec<(u32, String)> {
        let mut out = std::mem::take(&mut self.outbox);
        if !self.editing.is_empty() {
            out.retain(|(id, text)| {
                if !self.editing.contains_key(id) {
                    return true;
                }
                let held = self.held.entry(*id).or_default();
                if held.len() < MAX_HELD {
                    held.push(text.clone());
                }
                false
            });
        }
        out
    }

    /// Case-insensitive lookup of an online player's client_id by display name.
    fn find_player_by_name(&self, name: &str) -> Option<u32> {
        let name = name.to_lowercase();
        self.players.iter()
            .find(|(_, p)| p.core.name.to_lowercase() == name)
            .map(|(&id, _)| id)
    }

    /// client_ids of every other online player co-located with `client_id`.
    fn others_at(&self, client_id: u32, loc: PlayerLocation) -> Vec<u32> {
        self.players.iter()
            .filter(|(id, p)| **id != client_id && p.core.location == loc)
            .map(|(id, _)| *id)
            .collect()
    }

    /// client_ids of every other online player sharing `faction`.
    fn others_with_faction(&self, client_id: u32, faction: Faction) -> Vec<u32> {
        self.players.iter()
            .filter(|(id, p)| **id != client_id && p.faction == faction)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Locations that should hear a yell from `loc`: itself, plus (for outdoor
    /// Areas only) every area directly connected via an exit.
    fn yell_locations(&self, loc: PlayerLocation) -> Vec<PlayerLocation> {
        let mut locs = vec![loc];
        if let Some(area_ref) = loc.as_area_ref() {
            if let Some(area) = self.world.get_area(area_ref) {
                for exit in area.exits.values() {
                    locs.push(PlayerLocation::area(exit.zone, exit.area_id));
                }
            }
        }
        locs
    }

    /// Load generated templates from save back into the mob registry and
    /// re-register them in generated_mob_templates for future saves.
    pub fn restore_generated_mobs(&mut self, templates: HashMap<String, MonsterTemplate>) {
        for (id, tmpl) in templates {
            self.world.mob_registry.insert(id.clone(), tmpl.clone());
            self.generated_mob_templates.insert(id, tmpl);
        }
    }

    fn spawn_initial_mobs(&mut self) {
        let mut spawns: Vec<(String, PlayerLocation)> = Vec::new();

        for zone in self.world.zones() {
            let coord = zone.coord;
            for area in zone.areas() {
                let loc = PlayerLocation::area(coord, area.id);
                for tid in &area.mob_spawns {
                    spawns.push((tid.clone(), loc));
                }
            }
        }
        for (&room_id, room) in &self.world.rooms {
            let loc = PlayerLocation::room(room_id);
            for tid in &room.mob_spawns {
                spawns.push((tid.clone(), loc));
            }
        }

        for (template_id, loc) in spawns {
            if let Some(tmpl) = self.world.mob_registry.get(&template_id) {
                let id = self.world.next_mob_id();
                let instance = MonsterInstance::spawn(id, tmpl, loc).dressed(tmpl, &self.world.object_registry);
                self.monsters.insert(id, instance);
            }
        }
    }

    /// The people and creatures in a place, as room lines: NPCs first.
    fn mob_lines_at(&self, loc: PlayerLocation) -> Vec<String> {
        let mut creatures: Vec<String> = self.monsters.values()
            .filter(|m| !m.dead && m.core.location == loc)
            .filter_map(|m| self.world.mob_registry.get(&m.template_id))
            .map(|tmpl| tmpl.room_look.clone())
            .collect();
        creatures.sort();
        let mut lines = crate::npcs::room_lines(self, loc);
        lines.extend(creatures);
        lines
    }

    /// A player walked into an outdoor area: count the visit, then give the
    /// area its chance to generate a new creature.
    pub fn arrive_in_area(&mut self, area_ref: AreaRef) {
        if let Some(a) = self.world.get_area_mut(area_ref) {
            a.evolution.record_arrival(self.clock.now());
        }
        self.try_generate_mob(area_ref);
    }

    /// Run the procedural mob generation check for the given area.
    /// Silently no-ops if the area ref is invalid or the formula doesn't fire.
    pub fn try_generate_mob(&mut self, area_ref: AreaRef) {
        let zone = match self.world.get_zone(area_ref.zone) {
            Some(z) => z,
            None    => return,
        };
        let area = match zone.get_area(area_ref.area_id) {
            Some(a) => a,
            None    => return,
        };

        let ctx = mob_gen::build_context(zone, area, &self.world.mob_registry, &self.monsters);
        let mut rng = StdRng::from_entropy();
        if !mob_gen::should_generate(&ctx, &mut rng) {
            return;
        }

        let mut tmpl = mob_gen::generate(&ctx, &mut rng);
        let id       = mob_gen::unique_id(&tmpl.id, &self.world.mob_registry);
        tmpl.id      = id.clone();

        let mob_id  = self.world.next_mob_id();
        let loc     = PlayerLocation::area(area_ref.zone, area_ref.area_id);
        let instance = MonsterInstance::spawn(mob_id, &tmpl, loc).dressed(&tmpl, &self.world.object_registry);

        self.world.mob_registry.insert(id.clone(), tmpl.clone());
        self.generated_mob_templates.insert(id, tmpl);
        self.monsters.insert(mob_id, instance);
    }

    pub fn add_player(
        &mut self,
        client_id:    u32,
        character_id: &str,
        name:         &str,
        location:     PlayerLocation,
    ) {
        let core = MobCore::new(client_id, name, 100, location);
        self.players.insert(client_id, Player::new(core, character_id));
    }

    pub fn client_for_character(&self, character_id: &str) -> Option<u32> {
        self.players.iter()
            .find(|(_, p)| p.character_id == character_id)
            .map(|(&id, _)| id)
    }

    /// Moves a live player to a new connection, keeping their in-memory state.
    /// Used when a character logs in again while already online, so the old
    /// session is taken over instead of a second copy being loaded from disk.
    pub fn transfer_player(&mut self, from: u32, to: u32) -> bool {
        if from == to || self.players.contains_key(&to) {
            return false;
        }
        let Some(mut p) = self.players.remove(&from) else { return false };
        p.core.id = to;
        self.players.insert(to, p);
        // The new connection is not in edit mode; what was held for the old one
        // goes to it now.
        self.editing.remove(&from);
        for text in self.held.remove(&from).unwrap_or_default() {
            self.push_outbox(to, text);
        }
        true
    }

    /// Drops the AI-description state kept for a character, so a deleted
    /// character's limits and proposals never pass to a new one.
    pub fn forget_character(&mut self, character_id: &str) {
        self.proposals.remove(character_id);
        self.describe_times.remove(character_id);
        self.ai_busy.remove(character_id);
    }

    pub fn remove_player(&mut self, client_id: u32) {
        if let Some(place) = self.players.get(&client_id).map(|p| p.core.location) {
            let ev = crate::events::Event::player(crate::events::EventKind::Logout, client_id, place);
            crate::events::happened(self, [ev]);
        }
        if let Some(p) = self.players.remove(&client_id) {
            self.proposals.remove(&p.character_id);
        }
        self.editing.remove(&client_id);
        self.held.remove(&client_id);
        self.more.remove(&client_id);
    }

    /// (page length, page width) for a client; length None means paging is off.
    pub fn page_size(&self, client_id: u32) -> (Option<u16>, u16) {
        let reported = self.reported_windows.get(&client_id).copied();
        let player = self.players.get(&client_id);
        (
            pager::page_length(player.and_then(|p| p.preferred_page_length), reported.map(|(_, h)| h)),
            pager::page_width(player.and_then(|p| p.preferred_page_width), reported.map(|(w, _)| w)),
        )
    }

    /// Returns what fits on one page; the rest waits for `more_input`.
    pub fn page(&mut self, client_id: u32, text: String) -> String {
        let (Some(length), width) = self.page_size(client_id) else { return text };
        match pager::split_page(&text, length, width) {
            (page, Some(rest)) => {
                self.more.insert(client_id, rest);
                format!("{page}{}", pager::MORE_PROMPT)
            }
            (page, None) => {
                self.more.remove(&client_id);
                page
            }
        }
    }

    /// Handles input while output is paused at --More--. Enter shows the next
    /// page and `q` stops; anything else drops the rest and returns None so the
    /// input runs as a command. A bare `q` with nothing paused is swallowed too:
    /// `q` alone would otherwise mean `quit`, and a player answering a --More--
    /// that a reboot (or a double press) already cleared would be logged out.
    pub fn more_input(&mut self, client_id: u32, input: &str) -> Option<String> {
        let input = input.trim();
        if input.eq_ignore_ascii_case("q") {
            let note = if self.more.remove(&client_id).is_some() { "" } else { "Nothing to page. Type 'quit' to leave.\n" };
            return Some(format!("{note}{{c}}>{{/}} "));
        }
        if input.is_empty() {
            let rest = self.more.remove(&client_id)?;
            return Some(self.page(client_id, rest));
        }
        self.more.remove(&client_id);
        None
    }

    pub fn snapshot_character(&self, client_id: u32) -> Option<CharacterSave> {
        let p = self.players.get(&client_id)?;
        Some(CharacterSave {
            location:   p.core.location,
            health:     p.core.health,
            max_health: p.core.max_health,
            inventory:  p.inventory.clone(),
            equipment:  p.equipment.clone(),
            last_area:  p.last_area,
            preferred_page_length: p.preferred_page_length,
            preferred_page_width:  p.preferred_page_width,
            locker:     p.locker.clone(),
            description: p.description.clone(),
            npc_history: p.npc_history.clone(),
        })
    }

    /// A just-created character wakes in the starting clothes with their kit,
    /// personal items and papers in their locker.
    pub fn outfit_new_character(&mut self, client_id: u32, draft: &crate::creation::Draft) {
        let registry = &self.world.object_registry;
        let Some(p) = self.players.get_mut(&client_id) else { return };
        p.locker    = crate::creation::build_locker(draft, &p.character_id, &self.creation, registry);
        p.equipment = crate::creation::starting_equipment(&self.creation, registry);
    }

    /// The carried and stored parts of a save; location and health are the
    /// caller's, since it may refuse a location that no longer exists.
    pub fn restore_saved(&mut self, client_id: u32, cs: &CharacterSave) {
        let Some(p) = self.players.get_mut(&client_id) else { return };
        p.inventory = cs.inventory.clone();
        p.equipment = cs.equipment.clone();
        p.last_area = cs.last_area;
        p.preferred_page_length = cs.preferred_page_length;
        p.preferred_page_width  = cs.preferred_page_width;
        p.locker    = cs.locker.clone();
        p.description = cs.description.clone();
        p.npc_history = cs.npc_history.clone();
    }

    /// Snapshot for a reboot-refresh: the player is sent to `home` at full health,
    /// keeping everything they carry and wear.
    pub fn snapshot_character_at_home(&self, client_id: u32, home: PlayerLocation) -> Option<CharacterSave> {
        let mut snap = self.snapshot_character(client_id)?;
        snap.location  = home;
        snap.health    = snap.max_health;
        snap.last_area = None;
        Some(snap)
    }

    pub fn capture_world(&self, save: &mut WorldSave) {
        for zone in self.world.zones() {
            let coord = zone.coord;
            for area in zone.areas() {
                let key = format!("{}:{}:{}", coord.q, coord.r, area.id);
                save.area_objects.insert(key.clone(), area.objects.clone());
                save.area_evolution.insert(key, area.evolution.clone());
            }
        }
        for (&room_id, room) in self.world.rooms() {
            save.room_objects.insert(room_id, room.objects.clone());
        }
        save.generated_mob_templates = self.generated_mob_templates.clone();
        save.clock = Some(self.clock);
    }
}

/// Area mode (outdoor): all horizontal directions valid; Up/Down are vertical and don't apply.
/// Room mode: all 10 directions.
fn is_valid_direction(dir: Direction, in_area: bool) -> bool {
    if !in_area {
        return true;
    }
    !matches!(dir, Direction::Up | Direction::Down)
}

// Returns (output_text, keep_playing).
pub fn execute(cmd: Command, client_id: u32, state: &mut GameState) -> (String, bool) {
    match cmd {
        Command::Look(None)      => (describe_location(client_id, state), true),
        Command::Look(Some(dir)) => (look_direction(dir, client_id, state), true),
        Command::Examine(target) => (cmd_examine(&target, client_id, state), true),
        Command::LookAt(target)  => (cmd_look_at(&target, client_id, state), true),
        Command::Describe(arg)   => (crate::describe::cmd_describe(arg, client_id, state), true),
        Command::Go(dir)         => (go_direction(dir, client_id, state), true),
        Command::Enter(dir)      => (enter_fixture(dir, client_id, state), true),
        Command::Get(target)     => (cmd_get(&target, client_id, state), true),
        Command::Drop(target)    => (cmd_drop(&target, client_id, state), true),
        Command::PutIn { item, container }    => (cmd_put_in(&item, &container, client_id, state), true),
        Command::GetFrom { item, container }  => (cmd_get_from(&item, &container, client_id, state), true),
        Command::LookIn(container)            => (cmd_look_in(&container, client_id, state), true),
        Command::Open(target)                 => (cmd_open(&target, client_id, state), true),
        Command::Close(target)                => (cmd_close(&target, client_id, state), true),
        Command::Read(target)    => (cmd_read(&target, client_id, state), true),
        Command::Eat(target)     => (cmd_consume(&target, client_id, state), true),
        Command::Drink(target)   => (cmd_consume(&target, client_id, state), true),
        Command::UseItem(target) => (cmd_consume(&target, client_id, state), true),
        Command::Wield(target)   => (cmd_wield(&target, client_id, state), true),
        Command::Equip(target)   => (cmd_equip(&target, client_id, state), true),
        Command::Remove(target)  => (cmd_remove(&target, client_id, state), true),
        Command::Equipment       => (cmd_equipment(client_id, state), true),
        Command::Inventory       => (cmd_inventory(client_id, state), true),
        Command::WorldMap        => (state.world.world_map.render(), true),
        Command::Say(text)       => (cmd_say(&text, client_id, state), true),
        Command::Yell(text)      => (cmd_yell(&text, client_id, state), true),
        Command::Whisper { target, text } => (cmd_whisper(&target, &text, client_id, state), true),
        Command::Tell { target, text }    => (cmd_tell(&target, &text, client_id, state), true),
        Command::Gossip(text)    => (cmd_gossip(&text, client_id, state), true),
        Command::Talk(text)      => (crate::npcs::cmd_talk(&text, client_id, state), true),
        Command::Ask(text)       => (crate::npcs::cmd_ask(&text, client_id, state), true),
        Command::Ooc(text)       => (cmd_ooc(&text, client_id, state), true),
        Command::FactionChat(text) => (cmd_faction_chat(&text, client_id, state), true),
        Command::Help(topic)     => (help_text(topic.as_deref()), true),
        Command::OHelp(query)    => (cmd_ohelp(&query, state), true),
        Command::Time            => (describe_time(state.clock.now()), true),
        Command::Pref { name, value } =>
            (crate::prefs::cmd_pref(name.as_deref(), value.as_deref(), client_id, state), true),
        Command::Quit            => ("Farewell.\n".to_string(), false),
        // Admin commands are intercepted in the connection layer before reaching here.
        Command::Shutdown | Command::Reboot | Command::RebootRefresh | Command::Teleport(_)
        | Command::OFind(_) | Command::MobGen(_) | Command::AreaInfo | Command::EventLog(_) =>
            ("(admin command reached execute — this is a bug)\n".to_string(), true),
    }
}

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
                    let mob_lines = state.mob_lines_at(player.core.location);
                    let mut dirs: Vec<String> = area_exits(&state.world, area_ref).into_iter()
                        .map(|(d, _)| d.to_string())
                        .collect();
                    dirs.sort();
                    render_area(area, zone_name, &state.world.object_registry, &mob_lines, &dirs)
                }
                None => "(You are nowhere. This is a bug.)\n".to_string(),
            }
        }
        PlayerLocation::Room { room_id } => {
            let is_admin = state.players.get(&client_id).map(|p| p.is_admin).unwrap_or(false);
            let mob_lines = state.mob_lines_at(player.core.location);
            match state.world.get_room(room_id) {
                Some(room) => room.render(&state.world.object_registry, is_admin, &mob_lines),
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
fn area_exits(world: &World, area_ref: AreaRef) -> Vec<(Direction, PlayerLocation)> {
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
    dirs: &[String]) -> String
{
    let exits = if dirs.is_empty() { "none".to_string() } else { dirs.join(", ") };

    let header = format!("{{Y}}[ {} > {} ]{{/}}", zone_name, area.name);
    let mut out = format!("{}\n{}", header, area.description);
    if let Some(line) = stage_line(area.evolution.stage) {
        out.push(' ');
        out.push_str(line);
    }

    let mut extras: Vec<&str> = Vec::new();
    for obj in &area.objects {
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

fn look_direction(dir: Direction, client_id: u32, state: &GameState) -> String {
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return "(You don't exist. This is a bug.)\n".to_string(),
    };
    match player.core.location {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            let area = match state.world.get_area(area_ref) {
                Some(a) => a,
                None    => return "(You are nowhere. This is a bug.)\n".to_string(),
            };
            match area.exits.get(&dir) {
                Some(dest) => match state.world.get_area(*dest) {
                    Some(dest_area) => format!("To the {}: {}\n", dir, dest_area.name),
                    None            => String::new(),
                },
                None => format!("There is nothing to the {}.\n", dir),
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
                        None            => String::new(),
                    }
                }
                Some(ExitDestination::Fixture(_)) => {
                    format!("A building entrance leads {}.\n", dir)
                }
                None => format!("There is nothing to the {}.\n", dir),
            }
        }
    }
}

/// A place's GMCP id: a room by its number, an outdoor area as "area:<q>:<r>:<id>"
/// so the two can never collide.
fn gmcp_place_id(loc: PlayerLocation) -> serde_json::Value {
    match loc {
        PlayerLocation::Room { room_id } => room_id.into(),
        PlayerLocation::Area { zone_q, zone_r, area_id } => format!("area:{zone_q}:{zone_r}:{area_id}").into(),
    }
}

/// Refuses a move, and tells a GMCP mapper so it does not draw a step that never happened.
fn wrong_way(dir: Direction, client_id: u32, state: &mut GameState) -> String {
    state.gmcp_out.push((client_id, "Room.WrongDir".to_string(), format!("\"{dir}\"")));
    "You can't go that way.\n".to_string()
}

/// Moves a player through the event path: `Leave` may be refused, then the
/// move happens and `Leave` and `Arrive` are reported. `last_area`, when
/// given, replaces the area a building exit returns to, before any listener
/// runs. Err holds the refusal to show.
fn relocate(client_id: u32, to: PlayerLocation, route: Route, last_area: Option<Option<PlayerLocation>>,
            state: &mut GameState) -> Result<(), String> {
    use crate::events::{Event, EventKind};
    let Some(from) = state.players.get(&client_id).map(|p| p.core.location) else { return Err(String::new()) };
    if from == to {
        if let (Some(last), Some(p)) = (last_area, state.players.get_mut(&client_id)) {
            p.last_area = last;
        }
        return Ok(());
    }
    let leave = Event::player(EventKind::Leave, client_id, from).by(route);
    // A teleport is an admin's way out of anywhere, so nothing may refuse it.
    if route != Route::Unseen {
        crate::events::allow(state, &leave)?;
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.core.location = to;
        if let Some(last) = last_area {
            p.last_area = last;
        }
    }
    let came = match route {
        Route::Exit(d) => Route::Exit(d.opposite()),
        other          => other,
    };
    crate::events::happened(state, [leave, Event::player(EventKind::Arrive, client_id, to).by(came)]);
    Ok(())
}

/// A refused step: the refusal for the player, and `Room.WrongDir` so a
/// client's mapper knows the step was not taken.
fn refused_step(dir: Direction, refusal: String, client_id: u32, state: &mut GameState) -> String {
    state.gmcp_out.push((client_id, "Room.WrongDir".to_string(), format!("\"{dir}\"")));
    refusal
}

fn go_direction(dir: Direction, client_id: u32, state: &mut GameState) -> String {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            if !is_valid_direction(dir, true) {
                return wrong_way(dir, client_id, state);
            }
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };

            // Area exit takes priority.
            let area_exit = state.world
                .get_area(area_ref)
                .and_then(|area| area.exits.get(&dir).copied());
            if let Some(new_ref) = area_exit {
                let to = PlayerLocation::area(new_ref.zone, new_ref.area_id);
                if let Err(refused) = relocate(client_id, to, Route::Exit(dir), None, state) {
                    return refused_step(dir, refused, client_id, state);
                }
                state.arrive_in_area(new_ref);
                return describe_location(client_id, state);
            }

            // No area exit — auto-enter a gateway fixture that accepts this direction.
            let gateway_room = state.world.find_gateway(area_ref, dir);
            if let Some(room_id) = gateway_room {
                if let Err(refused) = relocate(client_id, PlayerLocation::room(room_id), Route::Inside, Some(Some(loc)), state) {
                    return refused_step(dir, refused, client_id, state);
                }
                return describe_location(client_id, state);
            }

            wrong_way(dir, client_id, state)
        }
        PlayerLocation::Room { room_id } => {
            let dest = state.world
                .get_room(room_id)
                .and_then(|room| room.exits.get(&dir).cloned());
            match dest {
                Some(ExitDestination::Room { room_id: new_id }) => {
                    if let Err(refused) = relocate(client_id, PlayerLocation::room(new_id), Route::Exit(dir), None, state) {
                        return refused_step(dir, refused, client_id, state);
                    }
                    describe_location(client_id, state)
                }
                Some(ExitDestination::Fixture(fixture_ref)) => {
                    // The exit names the gateway it leads through, so its area is where the
                    // player steps out, even if they came in through a different gate.
                    let area_ref = AreaRef { zone: fixture_ref.zone, area_id: fixture_ref.area_id };
                    let to = PlayerLocation::area(area_ref.zone, area_ref.area_id);
                    if let Err(refused) = relocate(client_id, to, Route::Outside, Some(None), state) {
                        return refused_step(dir, refused, client_id, state);
                    }
                    state.arrive_in_area(area_ref);
                    describe_location(client_id, state)
                }
                None => wrong_way(dir, client_id, state),
            }
        }
    }
}

fn enter_fixture(dir: Direction, client_id: u32, state: &mut GameState) -> String {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    let area_ref = match loc.as_area_ref() {
        Some(r) => r,
        None    => return "You are already inside.\n".to_string(),
    };

    if !is_valid_direction(dir, true) {
        return "You can't go that way.\n".to_string();
    }

    // Find a gateway fixture matching this direction.
    let gateway_room = state.world.find_gateway(area_ref, dir);

    match gateway_room {
        Some(room_id) => {
            if let Err(refused) = relocate(client_id, PlayerLocation::room(room_id), Route::Inside, Some(Some(loc)), state) {
                return refused_step(dir, refused, client_id, state);
            }
            describe_location(client_id, state)
        }
        None => "There's nothing to enter here.\n".to_string(),
    }
}

/// How closely a player looks: `look <thing>` glances, `examine <thing>`
/// adds what a careful look turns up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Depth { Glance, Close }

fn cmd_examine(target: &str, client_id: u32, state: &GameState) -> String {
    inspect(target, client_id, state, Depth::Close)
}

fn cmd_look_at(target: &str, client_id: u32, state: &GameState) -> String {
    inspect(target, client_id, state, Depth::Glance)
}

fn inspect(target: &str, client_id: u32, state: &GameState, depth: Depth) -> String {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    let registry = &state.world.object_registry;

    let objects: &[ObjectInstance] = match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            match state.world.get_area(area_ref) {
                Some(a) => a.objects.as_slice(),
                None    => return "(You are nowhere.)\n".to_string(),
            }
        }
        PlayerLocation::Room { room_id } => {
            match state.world.get_room(room_id) {
                Some(r) => r.objects.as_slice(),
                None    => return "(You are nowhere.)\n".to_string(),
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

    let mut seen: Vec<(&ObjectInstance, Found)> = objects.iter().map(|o| (o, Found::Here)).collect();
    if let Some(p) = state.players.get(&client_id) {
        seen.extend(p.inventory.iter().map(|o| (o, Found::Carried)));
        seen.extend(EquipSlot::all().into_iter()
            .filter_map(|s| p.equipment.slot(s).as_ref())
            .map(|o| (o, Found::Worn)));
    }
    if let Some(i) = best_match(seen.iter().map(|(o, _)| *o), target, registry) {
        let (obj, place) = seen[i];
        return shown(obj, place);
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
            out.push_str(&equipment_seen(&p.equipment, registry));
        }
        return out;
    }

    if let Some(npc) = crate::npcs::find_here(state, loc, target) {
        let mut out = format!("{}{}\n", found_header(&npc.short, Found::Person), npc.description);
        if depth == Depth::Close
            && let Some(inst) = state.npcs.iter().find(|n| n.id == npc.id)
        {
            out.push_str(&equipment_seen(&inst.equipment, registry));
        }
        return out;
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
                out.push_str(&equipment_seen(&m.equipment, registry));
            }
        }
        return out;
    }

    format!("You don't see any '{}' here.\n", target)
}

/// What a careful look at an object adds: what it is made of, its size and
/// weight and condition, and the contents of an open container. Fixtures
/// have their own detailed text instead.
fn close_details(obj: &ObjectInstance, place: Found, client_id: u32, state: &GameState) -> String {
    let Some(tmpl) = state.world.object_registry.get(&obj.template_id) else { return String::new() };
    if tmpl.state_lines.is_some() {
        return String::new();
    }
    let size = format!("{} and {}, in {} condition", bulk_word(&tmpl.bulk), weight_word(&tmpl.weight), obj.condition.label());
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

fn bulk_word(b: &crate::world::object::Bulk) -> &'static str {
    use crate::world::object::Bulk::*;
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
fn equipment_seen(equipment: &crate::mob::player::Equipment, registry: &crate::world::ObjectRegistry) -> String {
    let mut held = Vec::new();
    let mut worn = Vec::new();
    for slot in EquipSlot::all() {
        if let Some(obj) = equipment.slot(slot) {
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

fn cmd_read(target: &str, client_id: u32, state: &GameState) -> String {
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    let registry = &state.world.object_registry;

    // Search inventory first, then the current location.
    let inventory = state.players.get(&client_id).map_or(&[][..], |p| p.inventory.as_slice());
    let all: Vec<&ObjectInstance> = inventory.iter().chain(location_objects(loc, &state.world)).collect();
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

fn cmd_consume(target: &str, client_id: u32, state: &mut GameState) -> String {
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

    let heal = tmpl.health_restore;
    if heal > 0 {
        let player = state.players.get_mut(&client_id).unwrap();
        player.core.health = (player.core.health + heal).min(player.core.max_health);
    }

    match tmpl.consume_message {
        Some(msg) => format!("{}\n", msg),
        None      => format!("You consume {}.\n", tmpl.short),
    }
}

fn parse_qty_target(input: &str) -> (u32, &str) {
    let Some((first, rest)) = input.split_once(' ') else { return (0, input) };
    let rest = rest.trim();
    match first.parse::<u32>() {
        Ok(n) if n > 0 && !rest.is_empty() => (n, rest),
        _                                  => (0, input),  // 0 = "all"
    }
}

fn cmd_get(target: &str, client_id: u32, state: &mut GameState) -> String {
    let (qty_req, name) = parse_qty_target(target);
    let loc = match state.players.get(&client_id) {
        Some(p) => p.core.location,
        None    => return String::new(),
    };

    let result: Option<(usize, ObjectInstance, String, bool)> = match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            let area = match state.world.get_area(area_ref) {
                Some(a) => a,
                None    => return "(You are nowhere.)\n".to_string(),
            };
            let registry = &state.world.object_registry;
            best_match(&area.objects, name, registry).and_then(|idx| {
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
            best_match(&room.objects, name, registry).and_then(|idx| {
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
            if stackable {
                let available = obj.quantity;
                let taking = if qty_req == 0 { available } else { qty_req.min(available) };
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
                if remaining > 0 {
                    // Ids name one stack each; clients key their item lists on them.
                    obj.id = uuid::Uuid::new_v4().to_string();
                }
                let player = state.players.get_mut(&client_id).unwrap();
                add_stacked(&mut player.inventory, obj, &state.world.object_registry);
                if taking == 1 {
                    format!("You pick up {}.\n", short)
                } else {
                    format!("You pick up {} x{}.\n", short, taking)
                }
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

fn cmd_drop(target: &str, client_id: u32, state: &mut GameState) -> String {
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
                if remaining > 0 {
                    obj.id = uuid::Uuid::new_v4().to_string();
                }
                let target = merge_target(location_objects(loc, &state.world), &obj, &state.world.object_registry);
                let floor = match loc {
                    PlayerLocation::Area { zone_q, zone_r, area_id } => state.world
                        .get_area_mut(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
                        .map(|a| &mut a.objects),
                    PlayerLocation::Room { room_id } => state.world.get_room_mut(room_id).map(|r| &mut r.objects),
                };
                if let Some(floor) = floor {
                    match target {
                        Some(i) => floor[i].quantity += dropping,
                        None    => floor.push(obj),
                    }
                }
                if dropping == 1 {
                    format!("You drop {}.\n", short)
                } else {
                    format!("You drop {} x{}.\n", short, dropping)
                }
            } else {
                state.players.get_mut(&client_id).unwrap().inventory.remove(idx);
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

/// Where a container named by a player is: something they carry, or a personal
/// locker in the room whose contents are theirs alone.
#[derive(Clone, Copy)]
enum ContainerAt {
    Carried(usize),
    /// Worn: a backpack on the back, a pouch on the belt.
    Worn(EquipSlot),
    Locker,
}

pub(crate) fn location_objects(loc: PlayerLocation, world: &World) -> &[ObjectInstance] {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => world
            .get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
            .map_or(&[], |a| a.objects.as_slice()),
        PlayerLocation::Room { room_id } => world.get_room(room_id).map_or(&[], |r| r.objects.as_slice()),
    }
}

enum ContainerError {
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

fn find_container(container: &str, client_id: u32, state: &GameState) -> Result<(ContainerAt, ObjectTemplate), ContainerError> {
    let registry = &state.world.object_registry;
    let Some(player) = state.players.get(&client_id) else { return Err(ContainerError::Missing) };
    let named = |obj: &ObjectInstance| registry.get(&obj.template_id).filter(|_| obj.matches(container, registry));
    let floor = location_objects(player.core.location, &state.world);
    let best_container = |objs: &'_ [ObjectInstance]| objs.iter().enumerate()
        .filter_map(|(i, o)| {
            let t = registry.get(&o.template_id).filter(|t| t.is_container())?;
            Some((o.match_rank(container, registry)?, i, t))
        })
        .min_by_key(|(rank, i, _)| (*rank, *i))
        .map(|(_, i, t)| (i, t));

    // A container wins over anything else of the same name, so carried
    // lockpicks do not hide the locker from `open lock`.
    if let Some((idx, tmpl)) = best_container(&player.inventory) {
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
    if let Some((_, t)) = best_container(floor) {
        return if t.is_personal() {
            Ok((ContainerAt::Locker, t.clone()))
        } else {
            Err(ContainerError::OnFloor(t.short.clone()))
        };
    }
    match player.inventory.iter().chain(worn.iter().map(|(_, o)| *o)).chain(floor).find_map(named) {
        Some(t) => Err(ContainerError::NotContainer(t.short.clone())),
        None    => Err(ContainerError::Missing),
    }
}

/// The stack in `objects` that `obj` would join. Items with a player-written
/// name or description, or bound to a different owner, never merge.
fn merge_target(objects: &[ObjectInstance], obj: &ObjectInstance, registry: &ObjectRegistry) -> Option<usize> {
    let stacks = registry.get(&obj.template_id).is_some_and(|t| t.is_stackable());
    let plain = |o: &ObjectInstance| o.custom_name.is_none() && o.custom_desc.is_none();
    if !stacks || !plain(obj) {
        return None;
    }
    objects.iter().position(|o| o.template_id == obj.template_id && plain(o) && o.bound_to == obj.bound_to)
}

fn add_stacked(objects: &mut Vec<ObjectInstance>, obj: ObjectInstance, registry: &ObjectRegistry) {
    match merge_target(objects, &obj, registry) {
        Some(i) => objects[i].quantity += obj.quantity,
        None    => objects.push(obj),
    }
}

fn container_holds(item: &str, container: &str, client_id: u32, state: &GameState) -> bool {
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

fn cmd_put_in(item: &str, container: &str, client_id: u32, state: &mut GameState) -> String {
    let (at, con_tmpl) = match find_container(container, client_id, state) {
        Ok(found) => found,
        Err(e)    => return e.message(container),
    };
    let registry = &state.world.object_registry;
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
    if held.len() >= con_tmpl.capacity as usize && merge_target(held, &player.inventory[item_idx], registry).is_none() {
        return format!("{} is full.\n", capitalize(&label));
    }

    let item_obj = player.inventory.remove(item_idx);
    let item_short = item_obj.short(registry).to_string();
    // Removing the item shifts a carried container that came after it.
    let at = match at {
        ContainerAt::Carried(c) if item_idx < c => ContainerAt::Carried(c - 1),
        other                                   => other,
    };
    add_stacked(contents_mut(player, at), item_obj, registry);

    format!("You put {} in {}.\n", item_short, label)
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None        => String::new(),
    }
}

/// Which contents a `get ... from` takes.
enum Take<'a> {
    All,
    /// The number `look in` shows beside the item, from 1.
    Nth(usize),
    /// The first item whose keywords start with this.
    First(&'a str),
    /// Every item whose visible name or keywords contain this (the dotted form).
    Every(&'a str),
}

impl<'a> Take<'a> {
    fn parse(item: &'a str, dotted: bool) -> Take<'a> {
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

fn cmd_get_from(item: &str, container: &str, client_id: u32, state: &mut GameState) -> String {
    take_from(Take::parse(item, false), container, client_id, state)
}

fn take_from(take: Take, container: &str, client_id: u32, state: &mut GameState) -> String {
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

    let count = contents(player, at).len();
    let taken: Vec<ObjectInstance> = match take {
        Take::All | Take::Nth(_) if count == 0 => return format!("{} is empty.\n", capitalize(&label)),
        Take::All => std::mem::take(contents_mut(player, at)),
        Take::Nth(n) if n == 0 || n > count =>
            return format!("{} holds items 1 to {}.\n", capitalize(&label), count),
        Take::Nth(n) => vec![contents_mut(player, at).remove(n - 1)],
        Take::First(name) => {
            let idx = best_match(contents(player, at), name, registry);
            match idx {
                Some(i) => vec![contents_mut(player, at).remove(i)],
                None    => return format!("There's no '{}' in {}.\n", name, label),
            }
        }
        Take::Every(text) => {
            let (matched, kept): (Vec<_>, Vec<_>) = std::mem::take(contents_mut(player, at))
                .into_iter()
                .partition(|obj| name_contains(obj, registry, text));
            *contents_mut(player, at) = kept;
            if matched.is_empty() {
                return format!("Nothing in {} is called '{}'.\n", label, text);
            }
            matched
        }
    };

    let mut out = String::new();
    for mut obj in taken {
        if obj.bound_to.is_none() && registry.get(&obj.template_id).is_some_and(|t| t.is_bonded_flag()) {
            obj.bound_to = Some(player.character_id.clone());
        }
        if obj.quantity > 1 {
            out.push_str(&format!("You take {} x{} from {}.\n", obj.short(registry), obj.quantity, label));
        } else {
            out.push_str(&format!("You take {} from {}.\n", obj.short(registry), label));
        }
        add_stacked(&mut player.inventory, obj, registry);
    }
    out
}

fn cmd_look_in(container: &str, client_id: u32, state: &GameState) -> String {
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

fn cmd_open(target: &str, client_id: u32, state: &mut GameState) -> String {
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

fn cmd_close(target: &str, client_id: u32, state: &mut GameState) -> String {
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
fn open_line(obj: &ObjectInstance, client_id: u32, state: &GameState) -> &'static str {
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

pub fn teleport(loc: PlayerLocation, client_id: u32, state: &mut GameState) -> String {
    let exists = match loc {
        PlayerLocation::Room { room_id } =>
            state.world.get_room(room_id).is_some(),
        PlayerLocation::Area { zone_q, zone_r, area_id } =>
            state.world.get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id }).is_some(),
    };
    if !exists {
        return match loc {
            PlayerLocation::Room { room_id } =>
                format!("No room with id {}.\n", room_id),
            PlayerLocation::Area { zone_q, zone_r, area_id } =>
                format!("No area at ({},{}) id={}.\n", zone_q, zone_r, area_id),
        };
    }
    // A building exit falls back to its own area; a remembered area from
    // before the teleport would send the player somewhere unrelated.
    let _ = relocate(client_id, loc, Route::Unseen, Some(None), state);
    describe_location(client_id, state)
}

// --- communication commands ---

fn cmd_say(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();
    let loc  = actor.core.location;

    let heard = format!("{{y}}{name} says, \"{text}\"{{/}}\n");
    for id in state.others_at(client_id, loc) {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "say", &name, &heard);
    }
    let said = format!("{{y}}You say, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "say", &name, &said);
    said
}

fn cmd_yell(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();
    let loc  = actor.core.location;

    let heard = format!("{{Y}}{name} yells, \"{text}\"{{/}}\n");
    for target_loc in state.yell_locations(loc) {
        for id in state.others_at(client_id, target_loc) {
            state.push_outbox(id, heard.clone());
            state.chat_gmcp(id, "yell", &name, &heard);
        }
    }
    let said = format!("{{Y}}You yell, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "yell", &name, &said);
    said
}

fn cmd_whisper(target: &str, text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let target = &escape_player_text(target);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();
    let loc  = actor.core.location;

    let Some(target_id) = state.find_player_by_name(target) else {
        return format!("No one named '{target}' is here.\n");
    };
    if target_id == client_id {
        return "You can't whisper to yourself.\n".to_string();
    }
    let target_loc = state.players[&target_id].core.location;
    if target_loc != loc {
        return format!("No one named '{target}' is here.\n");
    }

    let target_name = state.players[&target_id].core.name.clone();
    let heard = format!("{{m}}{name} whispers, \"{text}\"{{/}}\n");
    state.push_outbox(target_id, heard.clone());
    state.chat_gmcp(target_id, "whisper", &name, &heard);
    let said = format!("{{m}}You whisper to {target_name}, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "whisper", &name, &said);
    said
}

fn cmd_tell(target: &str, text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let target = &escape_player_text(target);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();

    let Some(target_id) = state.find_player_by_name(target) else {
        return format!("'{target}' is not online.\n");
    };
    if target_id == client_id {
        return "You can't tell yourself anything you don't already know.\n".to_string();
    }

    let target_name = state.players[&target_id].core.name.clone();
    let heard = format!("{{m}}{name} tells you, \"{text}\"{{/}}\n");
    state.push_outbox(target_id, heard.clone());
    state.chat_gmcp(target_id, "tell", &name, &heard);
    let said = format!("{{m}}You tell {target_name}, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "tell", &name, &said);
    said
}

fn cmd_gossip(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();

    let heard = format!("{{c}}{name} gossips, \"{text}\"{{/}}\n");
    let targets: Vec<u32> = state.players.keys().copied().filter(|&id| id != client_id).collect();
    for id in targets {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "gossip", &name, &heard);
    }
    let said = format!("{{c}}You gossip, \"{text}\"{{/}}\n");
    state.chat_gmcp(client_id, "gossip", &name, &said);
    said
}

fn cmd_ooc(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name = actor.core.name.clone();

    let heard = format!("{{K}}[OOC] {name}: {text}{{/}}\n");
    let targets: Vec<u32> = state.players.keys().copied().filter(|&id| id != client_id).collect();
    for id in targets {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "ooc", &name, &heard);
    }
    let said = format!("{{K}}[OOC] You: {text}{{/}}\n");
    state.chat_gmcp(client_id, "ooc", &name, &said);
    said
}

fn cmd_faction_chat(text: &str, client_id: u32, state: &mut GameState) -> String {
    let text = &escape_player_text(text);
    let Some(actor) = state.players.get(&client_id) else { return String::new(); };
    let name    = actor.core.name.clone();
    let faction = actor.faction;

    let heard = format!("{{G}}[{}] {name}: {text}{{/}}\n", faction.label());
    for id in state.others_with_faction(client_id, faction) {
        state.push_outbox(id, heard.clone());
        state.chat_gmcp(id, "faction", &name, &heard);
    }
    let said = format!("{{G}}[{}] You: {text}{{/}}\n", faction.label());
    state.chat_gmcp(client_id, "faction", &name, &said);
    said
}

fn cmd_inventory(client_id: u32, state: &GameState) -> String {
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return String::new(),
    };
    if player.inventory.is_empty() {
        return "You are carrying nothing.\n".to_string();
    }
    let registry = &state.world.object_registry;
    let mut out = "You are carrying:\n".to_string();
    for obj in &player.inventory {
        let name = obj.short(registry);
        let tmpl = registry.get(&obj.template_id);
        let tag = if tmpl.map(|t| matches!(t.category, ObjectCategory::Quest)).unwrap_or(false) {
            " {Y}[quest]{/}"
        } else if obj.bound_to.is_some() {
            " {C}[bound]{/}"
        } else {
            ""
        };
        if obj.quantity > 1 {
            out.push_str(&format!("  {} x{}{}\n", name, obj.quantity, tag));
        } else {
            out.push_str(&format!("  {} ({}){}\n", name, obj.condition.colored_label(), tag));
        }
    }
    out
}

fn cmd_wield(target: &str, client_id: u32, state: &mut GameState) -> String {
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

fn cmd_equip(target: &str, client_id: u32, state: &mut GameState) -> String {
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

fn cmd_remove(target: &str, client_id: u32, state: &mut GameState) -> String {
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

fn cmd_equipment(client_id: u32, state: &GameState) -> String {
    let player = match state.players.get(&client_id) {
        Some(p) => p,
        None    => return String::new(),
    };
    let registry = &state.world.object_registry;
    let mut out = "{Y}Equipment{/}\n".to_string();
    for slot in EquipSlot::all() {
        let entry = match player.equipment.slot(slot) {
            Some(obj) => format!("{} ({})", obj.short(registry), obj.condition.colored_label()),
            None      => "\u{2014}".to_string(),
        };
        out.push_str(&format!("  {:<19}{}\n", format!("{}:", slot.label()), entry));
    }
    out
}

fn cmd_ohelp(query: &OHelpQuery, state: &GameState) -> String {
    match query {
        OHelpQuery::Overview => ohelp_overview(),
        OHelpQuery::List     => ohelp_list(state),
        OHelpQuery::Search(text) => ohelp_search(text, state),
        OHelpQuery::Desc(text)   => ohelp_desc(text, state),
    }
}

fn ohelp_overview() -> String {
    "\
{Y}Object Reference  (ohelp){/}

  ohelp -list             list all registered objects
  ohelp <name>            search by name (partial match)
  ohelp -desc <text>      search descriptions
  ohelp <object_id>       full detail for a specific object\n"
        .to_string()
}

fn ohelp_list(state: &GameState) -> String {
    let reg = &state.world.object_registry;
    if reg.is_empty() {
        return "No objects are registered.\n".to_string();
    }
    let mut templates: Vec<&ObjectTemplate> = reg.values().collect();
    templates.sort_by_key(|t| t.id.as_str());

    let mut out = format!("{{Y}}Object Registry{{/}} — {} object{}\n\n", templates.len(),
        if templates.len() == 1 { "" } else { "s" });
    for t in &templates {
        out.push_str(&format!(
            "  {{c}}{:<26}{{/}} {:<38}  {}/{}\n",
            t.id, t.short,
            obj_category_label(&t.category),
            obj_material_label(&t.material),
        ));
    }
    out
}

fn ohelp_search(text: &str, state: &GameState) -> String {
    let reg = &state.world.object_registry;

    // Exact id match → full detail.
    if let Some(t) = reg.get(text) {
        return ohelp_detail(t);
    }

    // Substring match on any name.
    let mut matches: Vec<&ObjectTemplate> = reg.values()
        .filter(|t| t.names.iter().any(|n| n.contains(text)))
        .collect();

    if matches.is_empty() {
        return format!("No objects match '{}'.\n", text);
    }
    matches.sort_by_key(|t| t.id.as_str());

    let mut out = format!("{{Y}}Objects matching '{}'{{/}} — {} found\n\n", text, matches.len());
    for t in &matches {
        out.push_str(&format!(
            "  {{c}}{:<26}{{/}} {:<38}  {}/{}\n",
            t.id, t.short,
            obj_category_label(&t.category),
            obj_material_label(&t.material),
        ));
    }
    out
}

fn ohelp_desc(text: &str, state: &GameState) -> String {
    let reg = &state.world.object_registry;
    let mut matches: Vec<&ObjectTemplate> = reg.values()
        .filter(|t| t.description.contains(text))
        .collect();

    if matches.is_empty() {
        return format!("No object descriptions contain '{}'.\n", text);
    }
    matches.sort_by_key(|t| t.id.as_str());

    let mut out = format!(
        "{{Y}}Objects with description matching '{}'{{/}} — {} found\n\n",
        text, matches.len()
    );
    for t in &matches {
        out.push_str(&format!(
            "  {{c}}{:<26}{{/}} {}\n",
            t.id, t.short,
        ));
    }
    out
}

fn ohelp_detail(t: &ObjectTemplate) -> String {
    let flags: Vec<&str> = t.flags.iter().map(obj_flag_label).collect();
    let flags_str = if flags.is_empty() { "none".to_string() } else { flags.join(", ") };
    let names_str = t.names.join(", ");

    format!(
        "{{Y}}{id}{{/}}  [{{c}}{cat}{{/}}]\n\n  Names:     {names}\n  Short:     {short}\n  Weight:    {wt:<10}  Bulk: {bulk:<10}  Material: {mat}\n  Value:     {val}\n  Flags:     {flags}\n\n  {desc}\n",
        id   = t.id,
        cat  = obj_category_label(&t.category),
        names = names_str,
        short = t.short,
        wt   = obj_weight_label(&t.weight),
        bulk = obj_bulk_label(&t.bulk),
        mat  = obj_material_label(&t.material),
        val  = t.value,
        flags = flags_str,
        desc = t.description,
    )
}

fn obj_category_label(c: &ObjectCategory) -> &'static str {
    match c {
        ObjectCategory::Weapon       => "weapon",
        ObjectCategory::Armor        => "armor",
        ObjectCategory::Tool         => "tool",
        ObjectCategory::Consumable   => "consumable",
        ObjectCategory::Component    => "component",
        ObjectCategory::Container    => "container",
        ObjectCategory::Data         => "data",
        ObjectCategory::Currency     => "currency",
        ObjectCategory::TradeGood    => "trade_good",
        ObjectCategory::Quest        => "quest",
        ObjectCategory::Bonded       => "bonded",
        ObjectCategory::Structural      => "structural",
        ObjectCategory::CraftingStation => "crafting_station",
        ObjectCategory::Environmental   => "environmental",
        ObjectCategory::Toggle          => "toggle",
        ObjectCategory::Commerce        => "commerce",
        ObjectCategory::Coherence       => "coherence",
    }
}

fn obj_weight_label(w: &Weight) -> &'static str {
    match w {
        Weight::Tiny   => "tiny",
        Weight::Light  => "light",
        Weight::Medium => "medium",
        Weight::Heavy  => "heavy",
    }
}

fn obj_bulk_label(b: &Bulk) -> &'static str {
    match b {
        Bulk::Tiny   => "tiny",
        Bulk::Small  => "small",
        Bulk::Medium => "medium",
        Bulk::Large  => "large",
        Bulk::Huge   => "huge",
    }
}

fn obj_material_label(m: &Material) -> &'static str {
    match m {
        Material::Metal        => "metal",
        Material::Composite    => "composite",
        Material::Fabric       => "fabric",
        Material::Organic      => "organic",
        Material::AlienOrganic => "alien_organic",
        Material::Electronic   => "electronic",
        Material::Paper        => "paper",
        Material::Ceramic      => "ceramic",
        Material::Crystal      => "crystal",
        Material::Unknown      => "unknown",
    }
}

fn obj_flag_label(f: &ObjectFlag) -> &'static str {
    match f {
        ObjectFlag::NoDrop        => "NO_DROP",
        ObjectFlag::NoSell        => "NO_SELL",
        ObjectFlag::NoGive        => "NO_GIVE",
        ObjectFlag::NoTrade       => "NO_TRADE",
        ObjectFlag::Bonded        => "BONDED",
        ObjectFlag::EarthOrigin   => "EARTH_ORIGIN",
        ObjectFlag::CorporateIssue => "CORPORATE_ISSUE",
        ObjectFlag::SettlerMade   => "SETTLER_MADE",
        ObjectFlag::AlienMade     => "ALIEN_MADE",
        ObjectFlag::Salvaged      => "SALVAGED",
        ObjectFlag::Stackable     => "STACKABLE",
        ObjectFlag::TwoHanded     => "TWO_HANDED",
        ObjectFlag::LightSource   => "LIGHT_SOURCE",
        ObjectFlag::Perishable    => "PERISHABLE",
        ObjectFlag::Restricted    => "RESTRICTED",
        ObjectFlag::Hidden        => "HIDDEN",
        ObjectFlag::Quest         => "QUEST",
        ObjectFlag::Personal      => "PERSONAL",
        ObjectFlag::Closeable     => "CLOSEABLE",
    }
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Area, AreaRef, HexCoord, Room, World, Zone};
    use crate::world::hex::{ExitDestination, FixtureRef};
    use crate::world::object::{ObjectCategory, ObjectTemplate};
    use std::collections::HashMap;

    const CLIENT: u32 = 0;
    const ROOM_ID: u32 = 10;

    fn start_loc() -> PlayerLocation {
        PlayerLocation::area(HexCoord::new(0, 0), 1)
    }

    fn make_state() -> GameState {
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
            bulk:         Default::default(),
            material:     Default::default(),
            flags:        vec![],
            value:        0,
            equip_slot:       None,
            health_restore:   0,
            consume_message:  None,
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
        });

        let mut state = GameState::new(world);
        state.add_player(CLIENT, "tester", "Tester", start_loc());
        state
    }

    #[test]
    fn deleting_a_character_destroys_its_bound_items_everywhere() {
        let mut state = make_state();
        let bound = |owner: &str| { let mut o = ObjectInstance::new("gate"); o.bound_to = Some(owner.into()); o };
        let mut crate_on_floor = ObjectInstance::new("gate");
        crate_on_floor.contents = vec![bound("ann"), ObjectInstance::new("gate")];
        state.world.get_room_mut(ROOM_ID).unwrap().objects = vec![bound("ann"), crate_on_floor];
        let area = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        state.world.get_area_mut(area).unwrap().objects.push(bound("ann"));
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.inventory = vec![bound("ann"), bound("tester")];
        p.locker = vec![bound("ann")];
        p.equipment.torso = Some(bound("ann"));

        assert_eq!(state.remove_bound("ann"), 6);
        let room = &state.world.get_room(ROOM_ID).unwrap().objects;
        assert_eq!(room.len(), 1, "the crate stays");
        assert_eq!(room[0].contents.len(), 1, "with its unbound contents");
        assert!(state.world.get_area(area).unwrap().objects.iter().all(|o| o.bound_to.is_none()));
        let p = &state.players[&CLIENT];
        assert_eq!(p.inventory.len(), 1, "the player's own bound item stays");
        assert!(p.locker.is_empty() && p.equipment.torso.is_none());
    }

    fn gmcp(state: &mut GameState) -> Vec<(u32, String, serde_json::Value)> {
        let ids: Vec<u32> = state.players.keys().copied().collect();
        state.gmcp_clients.extend(ids);
        state.take_gmcp().into_iter()
            .map(|(id, m, d)| (id, m, serde_json::from_str(&d).unwrap()))
            .collect()
    }

    /// The messages one client got, by name.
    fn sent_to(sent: &[(u32, String, serde_json::Value)], client: u32) -> Vec<(&str, &serde_json::Value)> {
        sent.iter().filter(|(id, _, _)| *id == client).map(|(_, m, d)| (m.as_str(), d)).collect()
    }

    fn named<'a>(sent: &'a [(u32, String, serde_json::Value)], client: u32, message: &str) -> Vec<&'a serde_json::Value> {
        sent.iter().filter(|(id, m, _)| *id == client && m == message).map(|(_, _, d)| d).collect()
    }

    #[test]
    fn login_sends_the_whole_picture_once() {
        let mut state = make_state();
        let sent = gmcp(&mut state);
        let names: Vec<&str> = sent_to(&sent, CLIENT).iter().map(|(m, _)| *m).collect();
        assert_eq!(names, vec![
            "Char.Name", "Char.StatusVars", "Comm.Channel.List", "Char.Status", "Char.Vitals",
            "IRE.Time.List", "Char.Items.List", "Room.Info", "External.Discord.Status",
            "Room.Players", "Char.Items.List",
        ]);
        assert_eq!(*named(&sent, CLIENT, "Char.Name")[0], serde_json::json!({ "name": "Tester", "fullname": "Tester" }));
        assert_eq!(named(&sent, CLIENT, "Char.Vitals")[0]["string"], format!("H:{0}/{0}", state.players[&CLIENT].core.max_health));
        assert_eq!(named(&sent, CLIENT, "Comm.Channel.List")[0].as_array().unwrap().len(), 7);
        assert_eq!(named(&sent, CLIENT, "Char.Items.List")[0]["location"], "inv");
        assert_eq!(named(&sent, CLIENT, "Char.Items.List")[1]["location"], "room");
        execute(Command::Look(None), CLIENT, &mut state);
        assert!(gmcp(&mut state).is_empty(), "nothing changed, nothing sent");
    }

    #[test]
    fn room_info_carries_the_mapper_fields_and_description() {
        let mut state = make_state();
        let sent = gmcp(&mut state);
        assert_eq!(*named(&sent, CLIENT, "Room.Info")[0], serde_json::json!({
            "num": "area:0:0:1", "name": "Start Area", "zone": "Test Zone", "area": "Test Zone",
            "desc": "The starting area.", "exits": { "north": "area:0:0:2" },
        }));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let sent = gmcp(&mut state);
        let names: Vec<&str> = sent_to(&sent, CLIENT).iter().map(|(m, _)| *m).collect();
        assert_eq!(names, vec!["Room.Info", "External.Discord.Status", "Room.Players", "Char.Items.List"],
            "a move sends the new place and its full lists");
        assert_eq!(named(&sent, CLIENT, "Room.Info")[0]["num"], "area:0:0:2");
    }

    #[test]
    fn room_info_for_a_room_leads_back_to_the_area_outside() {
        let state = make_state();
        assert_eq!(state.room_info(PlayerLocation::room(ROOM_ID)).unwrap(), serde_json::json!({
            "num": ROOM_ID, "name": "Test Room", "zone": "Test Zone", "area": "Test Zone",
            "desc": "A test room.", "terrain": "inside", "exits": { "south": "area:0:0:2" },
        }));
    }

    #[test]
    fn room_info_lists_gateways_that_have_a_direction() {
        let mut state = make_state();
        let at = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(state.room_info(at).unwrap()["exits"], serde_json::json!({ "south": "area:0:0:1" }),
            "a gateway with no direction is left off the map");
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("north".into());
        assert_eq!(state.room_info(at).unwrap()["exits"],
            serde_json::json!({ "south": "area:0:0:1", "north": ROOM_ID }));
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("south".into());
        assert_eq!(state.room_info(at).unwrap()["exits"], serde_json::json!({ "south": "area:0:0:1" }),
            "an area exit wins over a gateway the same way, as it does when walking");
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("down".into());
        assert_eq!(state.room_info(at).unwrap()["exits"], serde_json::json!({ "south": "area:0:0:1" }),
            "outdoors nobody can walk up or down, so the map is not told they can");
    }

    #[test]
    fn the_exits_line_lists_a_gateway_that_names_its_direction() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let (out, _) = execute(Command::Look(None), CLIENT, &mut state);
        assert!(out.contains("Exits:{/} south\n"), "a gate with no direction is not listed: {out}");
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("north".into());
        let (out, _) = execute(Command::Look(None), CLIENT, &mut state);
        assert!(out.contains("Exits:{/} north, south\n"), "{out}");
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("down".into());
        let (out, _) = execute(Command::Look(None), CLIENT, &mut state);
        assert!(out.contains("Exits:{/} south\n"), "nobody walks down outdoors: {out}");
    }

    #[test]
    fn room_info_gateway_exits_lead_where_walking_goes() {
        let mut state = make_state();
        let mut hatch = state.world.object_registry["gate"].clone();
        hatch.id = "hatch".into();
        hatch.connects_to_room = Some(99);
        hatch.direction = Some("north".into());
        state.world.object_registry.insert("hatch".into(), hatch);
        let at = AreaRef { zone: HexCoord::new(0, 0), area_id: 2 };
        state.world.get_area_mut(at).unwrap().objects.push(ObjectInstance::new("hatch"));
        let info = state.room_info(PlayerLocation::area(at.zone, at.area_id)).unwrap();
        assert_eq!(state.world.find_gateway(at, Direction::North), Some(ROOM_ID),
            "the undirected gate comes first, so walking north enters it");
        assert_eq!(info["exits"]["north"], ROOM_ID, "and the map says the same");
    }

    #[test]
    fn a_refused_move_tells_the_mapper() {
        let mut state = make_state();
        gmcp(&mut state);
        execute(Command::Go(Direction::East), CLIENT, &mut state);
        assert_eq!(gmcp(&mut state), vec![(CLIENT, "Room.WrongDir".to_string(), serde_json::json!("east"))]);
    }

    #[test]
    fn everything_is_sent_again_when_asked() {
        let mut state = make_state();
        gmcp(&mut state);
        state.gmcp_views.remove(&CLIENT);
        assert_eq!(gmcp(&mut state).len(), 11, "after GmcpReady the whole picture goes out again");
        state.remove_player(CLIENT);
        assert!(gmcp(&mut state).is_empty());
        assert!(state.gmcp_views.is_empty(), "a player who left is forgotten");
    }

    #[test]
    fn players_arriving_and_leaving_are_reported() {
        let mut state = make_state();
        gmcp(&mut state);
        state.add_player(2, "bob", "Bob", start_loc());
        let sent = gmcp(&mut state);
        assert_eq!(named(&sent, CLIENT, "Room.AddPlayer"), vec![&serde_json::json!({ "name": "Bob", "fullname": "Bob" })]);
        assert_eq!(named(&sent, 2, "Room.Players")[0], &serde_json::json!([{ "name": "Tester", "fullname": "Tester" }]));
        execute(Command::Go(Direction::North), 2, &mut state);
        let sent = gmcp(&mut state);
        assert_eq!(named(&sent, CLIENT, "Room.RemovePlayer"), vec![&serde_json::json!("Bob")]);
    }

    #[test]
    fn vitals_and_status_go_out_when_they_change() {
        let mut state = make_state();
        gmcp(&mut state);
        state.players.get_mut(&CLIENT).unwrap().core.health = 3;
        let sent = gmcp(&mut state);
        assert_eq!(named(&sent, CLIENT, "Char.Vitals")[0]["hp"], 3);
        state.players.get_mut(&CLIENT).unwrap().faction = Faction::Corporate;
        let sent = gmcp(&mut state);
        assert_eq!(*named(&sent, CLIENT, "Char.Status")[0], serde_json::json!({ "faction": Faction::Corporate.label() }),
            "only the changed status key");
    }

    #[test]
    fn items_picked_up_and_dropped_are_reported_both_ways() {
        let mut state = make_state_with_container();
        state.world.object_registry.get_mut("pebble").unwrap().room_look = "A pebble lies here.".into();
        gmcp(&mut state);
        let pebble = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "pebble").unwrap().id.clone();
        execute(Command::Drop("pebble".into()), CLIENT, &mut state);
        let sent = gmcp(&mut state);
        let removed = named(&sent, CLIENT, "Char.Items.Remove");
        let added = named(&sent, CLIENT, "Char.Items.Add");
        assert_eq!((removed[0]["location"].as_str(), removed[0]["item"]["id"].as_str()), (Some("inv"), Some(pebble.as_str())));
        assert_eq!(*added[0], serde_json::json!({ "location": "room", "item": { "id": pebble, "name": "a pebble", "attrib": "t" } }));
        execute(Command::Get("pebble".into()), CLIENT, &mut state);
        let sent = gmcp(&mut state);
        assert_eq!(named(&sent, CLIENT, "Char.Items.Remove")[0]["location"], "room");
        assert_eq!(named(&sent, CLIENT, "Char.Items.Add")[0]["location"], "inv");
    }

    #[test]
    fn a_changed_stack_is_an_update_in_the_inventory() {
        let mut state = make_state_with_container();
        state.world.object_registry.get_mut("pebble").unwrap().flags.push(ObjectFlag::Stackable);
        gmcp(&mut state);
        state.players.get_mut(&CLIENT).unwrap().inventory.iter_mut()
            .find(|o| o.template_id == "pebble").unwrap().quantity = 4;
        let sent = gmcp(&mut state);
        assert_eq!(named(&sent, CLIENT, "Char.Items.Update")[0]["item"]["name"], "a pebble x4");
    }

    #[test]
    fn chat_reaches_the_chat_window_of_speaker_and_listener() {
        let mut state = make_state();
        state.add_player(2, "bob", "Bob", start_loc());
        gmcp(&mut state);
        execute(Command::Say("hi".into()), CLIENT, &mut state);
        let sent = gmcp(&mut state);
        assert_eq!(*named(&sent, 2, "Comm.Channel.Text")[0],
            serde_json::json!({ "channel": "say", "talker": "Tester", "text": "Tester says, \"hi\"" }));
        assert_eq!(*named(&sent, 2, "Comm.Channel")[0],
            serde_json::json!({ "chan": "say", "player": "Tester", "msg": "Tester says, \"hi\"" }));
        assert_eq!(named(&sent, CLIENT, "Comm.Channel.Text")[0]["text"], "You say, \"hi\"");
    }

    #[test]
    fn clients_without_gmcp_get_nothing() {
        let mut state = make_state();
        state.add_player(2, "bob", "Bob", start_loc());
        execute(Command::Say("hi".into()), CLIENT, &mut state);
        assert!(state.take_gmcp().is_empty(), "nobody asked for GMCP");
        state.gmcp_clients.insert(2);
        execute(Command::Say("hi".into()), CLIENT, &mut state);
        let sent = state.take_gmcp();
        assert!(!sent.is_empty() && sent.iter().all(|(id, _, _)| *id == 2), "only Bob's client");
    }

    #[test]
    fn room_info_goes_out_again_when_the_place_changes() {
        let mut state = make_state();
        gmcp(&mut state);
        let area = state.world.get_area_mut(AreaRef { zone: HexCoord::new(0, 0), area_id: 1 }).unwrap();
        area.description = "The starting area, trampled.".into();
        let sent = gmcp(&mut state);
        assert_eq!(named(&sent, CLIENT, "Room.Info")[0]["desc"], "The starting area, trampled.");
        assert!(gmcp(&mut state).is_empty(), "and only once");
    }

    #[test]
    fn channel_players_reveal_no_rivals_faction() {
        let mut state = make_state();
        state.add_player(2, "bob", "Bob", start_loc());
        state.add_player(3, "cy", "Cy", start_loc());
        state.players.get_mut(&3).unwrap().faction = Faction::Corporate;
        gmcp(&mut state);
        state.gmcp_request(CLIENT, "Comm.Channel.Players", "");
        let sent = gmcp(&mut state);
        assert_eq!(*named(&sent, CLIENT, "Comm.Channel.Players")[0], serde_json::json!([
            { "name": "Bob",    "channels": ["tell", "gossip", "ooc", "faction"] },
            { "name": "Cy",     "channels": ["tell", "gossip", "ooc"] },
            { "name": "Tester", "channels": ["tell", "gossip", "ooc", "faction"] },
        ]));
    }

    #[test]
    fn a_bag_on_the_floor_shows_nothing_on_request() {
        let mut state = make_state_with_container();
        execute(Command::Drop("bag".into()), CLIENT, &mut state);
        gmcp(&mut state);
        let bag = location_objects(start_loc(), &state.world).iter().find(|o| o.template_id == "bag").unwrap().id.clone();
        state.gmcp_request(CLIENT, "Char.Items.Contents", &format!("\"{bag}\""));
        assert!(gmcp(&mut state).is_empty(), "as with look in, it must be picked up first");
    }

    #[test]
    fn a_split_stack_gets_its_own_id() {
        let mut state = make_state_with_container();
        state.world.object_registry.get_mut("pebble").unwrap().flags.push(ObjectFlag::Stackable);
        state.players.get_mut(&CLIENT).unwrap().inventory.iter_mut()
            .find(|o| o.template_id == "pebble").unwrap().quantity = 5;
        execute(Command::Drop("2 pebble".into()), CLIENT, &mut state);
        let held = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "pebble").unwrap().id.clone();
        let floor = location_objects(start_loc(), &state.world).iter().find(|o| o.template_id == "pebble").unwrap().id.clone();
        assert_ne!(held, floor, "drop");
        execute(Command::Get("1 pebble".into()), CLIENT, &mut state);
        let ids: Vec<&str> = state.players[&CLIENT].inventory.iter().map(|o| o.id.as_str()).collect();
        let unique: std::collections::HashSet<&str> = ids.iter().copied().collect();
        assert_eq!(ids.len(), unique.len(), "get: {ids:?}");
    }

    #[test]
    fn requests_are_answered() {
        let mut state = make_state_with_container();
        gmcp(&mut state);
        let bag = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "bag").unwrap().id.clone();
        state.gmcp_request(CLIENT, "Char.Items.Inv", "");
        state.gmcp_request(CLIENT, "char.items.contents", &format!("\"{bag}\""));
        state.gmcp_request(CLIENT, "Comm.Channel.Players", "");
        state.gmcp_request(CLIENT, "IRE.Time.Request", "");
        state.gmcp_request(CLIENT, "Char.Skills.Get", "{}");
        state.gmcp_request(CLIENT, "Made.Up.Thing", "");
        let sent = gmcp(&mut state);
        let names: Vec<&str> = sent_to(&sent, CLIENT).iter().map(|(m, _)| *m).collect();
        assert_eq!(names, vec!["Char.Items.List", "Char.Items.List", "Comm.Channel.Players", "IRE.Time.List", "Char.Skills.Groups"]);
        assert_eq!(named(&sent, CLIENT, "Char.Items.List")[1]["location"], format!("rep{bag}"));
        assert_eq!(named(&sent, CLIENT, "Comm.Channel.Players")[0][0]["name"], "Tester");
    }

    #[test]
    fn a_closed_container_shows_nothing_on_request() {
        let mut state = make_state_with_container();
        make_closeable(&mut state, "bag");
        gmcp(&mut state);
        let bag = state.players[&CLIENT].inventory.iter().find(|o| o.template_id == "bag").unwrap().id.clone();
        state.gmcp_request(CLIENT, "Char.Items.Contents", &format!("\"{bag}\""));
        assert!(gmcp(&mut state).is_empty());
        execute(Command::Open("bag".into()), CLIENT, &mut state);
        gmcp(&mut state);
        state.gmcp_request(CLIENT, "Char.Items.Contents", &format!("\"{bag}\""));
        assert_eq!(named(&gmcp(&mut state), CLIENT, "Char.Items.List").len(), 1);
    }

    #[test]
    fn room_info_names_have_no_colour_tags() {
        let mut state = make_state();
        state.world.get_room_mut(ROOM_ID).unwrap().name = "{R}Red{/} Room".into();
        assert_eq!(state.room_info(PlayerLocation::room(ROOM_ID)).unwrap()["name"], "Red Room");
    }

    #[test]
    fn go_north_moves_player() {
        let mut state = make_state();
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
        let (_, cont) = execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert!(cont);
        let expected = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(state.players[&CLIENT].core.location, expected);
    }

    #[test]
    fn go_blocked_keeps_location() {
        let mut state = make_state();
        execute(Command::Go(Direction::East), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    #[test]
    fn go_and_back_returns_to_start() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    #[test]
    fn quit_returns_false() {
        let mut state = make_state();
        let (_, cont) = execute(Command::Quit, CLIENT, &mut state);
        assert!(!cont);
    }

    #[test]
    fn look_returns_true() {
        let mut state = make_state();
        let (_, cont) = execute(Command::Look(None), CLIENT, &mut state);
        assert!(cont);
    }

    #[test]
    fn inventory_empty() {
        let mut state = make_state();
        let (out, _) = execute(Command::Inventory, CLIENT, &mut state);
        assert!(out.contains("nothing"));
    }

    #[test]
    fn multiple_clients_independent_locations() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let expected_north = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(state.players[&CLIENT].core.location, expected_north);
        assert_eq!(state.players[&1].core.location, start_loc());
    }

    // --- communication ---

    #[test]
    fn say_reaches_other_player_in_same_location() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        let (out, _) = execute(Command::Say("hello".to_string()), CLIENT, &mut state);
        assert!(out.contains("You say"));
        let outbox = state.take_outbox();
        assert_eq!(outbox, vec![(1, "{y}Tester says, \"hello\"{/}\n".to_string())]);
    }

    #[test]
    fn say_escapes_color_tags_and_control_chars_for_listeners() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Say("Hi {k}hidden{/} \x1b[5m".to_string()), CLIENT, &mut state);
        let outbox = state.take_outbox();
        assert_eq!(outbox, vec![(1, "{y}Tester says, \"Hi {{k}hidden{{/} [5m\"{/}\n".to_string())]);
        let shown = crate::color::colorize(&outbox[0].1, false);
        assert_eq!(shown, "Tester says, \"Hi {k}hidden{/} [5m\"\n");
    }

    #[test]
    fn gossip_escapes_color_tags() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Gossip("{R}LOUD".to_string()), CLIENT, &mut state);
        let (_, msg) = &state.take_outbox()[0];
        assert!(msg.contains("{{R}LOUD"), "got: {msg}");
    }

    #[test]
    fn others_see_a_player_come_and_go() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.add_player(2, "tester3", "Tester3", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (2, "Tester leaves north.\n".to_string()),
            (1, "Tester arrives from the south.\n".to_string()),
        ], "the leave line first, then the arrival");
    }

    #[test]
    fn a_refused_move_leaves_the_player_where_they_were() {
        use crate::events::{Event, EventKind, Listener, Verdict};
        struct Guard;
        impl Listener for Guard {
            fn name(&self) -> &'static str { "guard" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Leave] }
            fn before(&self, _: &Event, _: &GameState) -> Verdict {
                Verdict::Refuse("A guard steps into your path.\n".into())
            }
        }
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.events.register(Box::new(Guard));
        let (out, _) = execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(out, "A guard steps into your path.\n");
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
        assert!(state.take_outbox().is_empty(), "nobody saw a move that did not happen");
        assert!(crate::events::log_report(&state, 1).contains("refused by guard"));
    }

    #[test]
    fn going_into_and_out_of_a_building_reads_as_inside_and_outside() {
        let mut state = make_state();
        let area2 = PlayerLocation::area(HexCoord::new(0, 0), 2);
        state.add_player(1, "watcher", "Watcher", area2);
        state.add_player(2, "inside", "Inside", PlayerLocation::room(ROOM_ID));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        state.take_outbox();
        execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (1, "Tester goes inside.\n".to_string()),
            (2, "Tester comes in from outside.\n".to_string()),
        ]);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (2, "Tester goes outside.\n".to_string()),
            (1, "Tester comes out from inside.\n".to_string()),
        ]);
    }

    #[test]
    fn arrive_listeners_see_the_area_a_building_returns_to() {
        use crate::events::{Actions, Event, EventKind, Listener};
        use std::cell::RefCell;
        use std::rc::Rc;
        struct Spy(Rc<RefCell<Vec<Option<PlayerLocation>>>>);
        impl Listener for Spy {
            fn name(&self) -> &'static str { "spy" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Arrive] }
            fn after(&self, _: &Event, state: &GameState, _: &mut Actions) {
                self.0.borrow_mut().push(state.players[&CLIENT].last_area);
            }
        }
        let mut state = make_state();
        let seen = Rc::new(RefCell::new(Vec::new()));
        state.events.register(Box::new(Spy(seen.clone())));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Enter(Direction::North), CLIENT, &mut state);
        let area2 = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(*seen.borrow(), vec![None, Some(area2)]);
    }

    #[test]
    fn a_refused_step_tells_the_mapper_it_was_not_taken() {
        use crate::events::{Event, EventKind, Listener, Verdict};
        struct Wall;
        impl Listener for Wall {
            fn name(&self) -> &'static str { "wall" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Leave] }
            fn before(&self, _: &Event, _: &GameState) -> Verdict { Verdict::Refuse("No.\n".into()) }
        }
        let mut state = make_state();
        state.events.register(Box::new(Wall));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.gmcp_out, vec![(CLIENT, "Room.WrongDir".to_string(), "\"north\"".to_string())]);
        teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID),
            "nothing refuses a teleport");
    }

    #[test]
    fn teleporting_to_where_you_stand_is_not_seen() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.players.get_mut(&CLIENT).unwrap().last_area = Some(start_loc());
        teleport(start_loc(), CLIENT, &mut state);
        assert!(state.take_outbox().is_empty());
        assert_eq!(state.players[&CLIENT].last_area, None);
    }

    #[test]
    fn a_teleport_is_seen_as_vanishing_and_appearing() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.add_player(2, "tester3", "Tester3", PlayerLocation::room(ROOM_ID));
        teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![
            (1, "Tester is gone.\n".to_string()),
            (2, "Tester appears.\n".to_string()),
        ]);
    }

    #[test]
    fn leaving_the_game_is_seen_by_those_nearby() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.remove_player(CLIENT);
        assert_eq!(state.take_outbox(), vec![(1, "Tester leaves.\n".to_string())]);
        let log = crate::events::log_report(&state, 1);
        assert!(log.contains("Logout") && log.contains("done"), "{log}");
    }

    #[test]
    fn say_does_not_reach_other_locations() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        execute(Command::Say("hello".to_string()), CLIENT, &mut state);
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn yell_reaches_adjacent_area() {
        let mut state = make_state();
        // Area 2 is connected north of the start area (area 1).
        state.add_player(1, "tester2", "Tester2", PlayerLocation::area(HexCoord::new(0, 0), 2));
        execute(Command::Yell("incoming!".to_string()), CLIENT, &mut state);
        let outbox = state.take_outbox();
        assert_eq!(outbox, vec![(1, "{Y}Tester yells, \"incoming!\"{/}\n".to_string())]);
    }

    #[test]
    fn whisper_delivers_to_target_only() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        let (out, _) = execute(
            Command::Whisper { target: "tester2".to_string(), text: "psst".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("You whisper to Tester2"));
        assert_eq!(state.take_outbox(), vec![(1, "{m}Tester whispers, \"psst\"{/}\n".to_string())]);
    }

    #[test]
    fn whisper_fails_when_target_not_co_located() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        let (out, _) = execute(
            Command::Whisper { target: "tester2".to_string(), text: "psst".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("No one named"));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn tell_delivers_regardless_of_location() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        let (out, _) = execute(
            Command::Tell { target: "tester2".to_string(), text: "hey".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("You tell Tester2"));
        assert_eq!(state.take_outbox(), vec![(1, "{m}Tester tells you, \"hey\"{/}\n".to_string())]);
    }

    #[test]
    fn tell_unknown_player_fails() {
        let mut state = make_state();
        let (out, _) = execute(
            Command::Tell { target: "nobody".to_string(), text: "hey".to_string() },
            CLIENT, &mut state,
        );
        assert!(out.contains("not online"));
        assert!(state.take_outbox().is_empty());
    }

    #[test]
    fn gossip_reaches_everyone_online_regardless_of_location() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), 1, &mut state);
        state.take_outbox();
        execute(Command::Gossip("hi all".to_string()), CLIENT, &mut state);
        assert_eq!(state.take_outbox(), vec![(1, "{c}Tester gossips, \"hi all\"{/}\n".to_string())]);
    }

    #[test]
    fn faction_chat_reaches_only_same_faction() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        state.players.get_mut(&1).unwrap().faction = crate::faction::Faction::Corporate;
        execute(Command::FactionChat("status?".to_string()), CLIENT, &mut state);
        assert!(state.take_outbox().is_empty(), "different faction should not hear it");
    }

    #[test]
    fn faction_chat_reaches_same_faction_player() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        // Both default to Colonist.
        execute(Command::FactionChat("status?".to_string()), CLIENT, &mut state);
        assert_eq!(
            state.take_outbox(),
            vec![(1, "{G}[Colonist] Tester: status?{/}\n".to_string())]
        );
    }

    // --- direction restriction in area mode ---

    #[test]
    fn area_mode_east_fails_without_exit() {
        // East is a valid area direction but area 1 has no east exit — should still fail gracefully.
        let mut state = make_state();
        let (out, _) = execute(Command::Go(Direction::East), CLIENT, &mut state);
        assert!(out.contains("can't go"), "expected can't go, got: {out}");
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    #[test]
    fn area_mode_rejects_up() {
        let mut state = make_state();
        let (out, _) = execute(Command::Go(Direction::Up), CLIENT, &mut state);
        assert!(out.contains("can't go"));
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    // --- auto-enter fixture when no area exit in that direction ---

    #[test]
    fn go_auto_enters_fixture_when_no_area_exit() {
        let mut state = make_state();
        // Move to area 2 (has gateway fixture, no north exit — only south back to area 1).
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        // go north again: no north area exit → falls through to auto-enter the gateway fixture.
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(
            state.players[&CLIENT].core.location,
            PlayerLocation::room(ROOM_ID),
        );
    }

    // --- read ---

    fn make_state_with_data_items() -> GameState {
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
            weight: Default::default(), bulk: Default::default(),
            material: Default::default(), flags: vec![], value: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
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
            weight: Default::default(), bulk: Default::default(),
            material: Default::default(), flags: vec![], value: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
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
            weight: Default::default(), bulk: Default::default(),
            material: Default::default(), flags: vec![], value: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
            coherence_driven: false, persist_state: false,
        });

        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("note"));
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("photo"));
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("knife"));
        state
    }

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

    // --- behavior gates (quest / bonded / no_drop) ---

    fn make_state_with_gated_items() -> GameState {
        let mut state = make_state();
        let registry = &mut state.world.object_registry;

        registry.insert("relic".to_string(), ObjectTemplate {
            id: "relic".to_string(), names: vec!["relic".to_string()],
            short: "an alien relic".to_string(), room_look: "An alien relic rests here.".to_string(),
            description: "A pulsing fragment of alien origin.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Quest,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        registry.insert("pass".to_string(), ObjectTemplate {
            id: "pass".to_string(), names: vec!["pass".to_string(), "access pass".to_string()],
            short: "an access pass".to_string(), room_look: "An access pass sits here.".to_string(),
            description: "A Corporate access pass, biometrically encoded.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Bonded,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![ObjectFlag::Bonded], value: 50,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        registry.insert("nodrop_key".to_string(), ObjectTemplate {
            id: "nodrop_key".to_string(), names: vec!["key".to_string()],
            short: "a key".to_string(), room_look: "A key rests here.".to_string(),
            description: "A key.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Tool,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![ObjectFlag::NoDrop], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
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

    // --- container (put in / get from / look in) ---

    fn make_state_with_container() -> GameState {
        let mut state = make_state();
        let registry = &mut state.world.object_registry;

        registry.insert("bag".to_string(), ObjectTemplate {
            id: "bag".to_string(), names: vec!["bag".to_string()],
            short: "a canvas bag".to_string(), room_look: String::new(),
            description: "A sturdy canvas bag.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Container,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 10,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 5,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        registry.insert("pebble".to_string(), ObjectTemplate {
            id: "pebble".to_string(), names: vec!["pebble".to_string()],
            short: "a pebble".to_string(), room_look: String::new(),
            description: "A small smooth pebble.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Component,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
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
    fn make_state_with_locker() -> GameState {
        let mut state = make_state_with_container();
        state.world.object_registry.insert("locker".to_string(), ObjectTemplate {
            id: "locker".to_string(), names: vec!["locker".to_string()],
            short: "a cargo locker".to_string(), room_look: String::new(),
            description: "A tall steel locker.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Structural,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![ObjectFlag::Personal], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 2,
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
        for input in ["done", "1", "1"] {
            draft.input(input, &state.creation, &state.world.object_registry);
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

    fn make_closeable(state: &mut GameState, id: &str) {
        state.world.object_registry.get_mut(id).unwrap().flags.push(ObjectFlag::Closeable);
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

    #[test]
    fn stacks_taken_from_the_locker_merge_with_carried_ones() {
        let mut state = make_state_with_locker();
        state.world.object_registry.get_mut("pebble").unwrap().flags = vec![ObjectFlag::Stackable];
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
    fn a_full_locker_still_takes_more_of_a_stack_it_holds() {
        let mut state = make_state_with_locker();
        state.world.object_registry.get_mut("pebble").unwrap().flags = vec![ObjectFlag::Stackable];
        let p = state.players.get_mut(&CLIENT).unwrap();
        p.locker = vec![ObjectInstance::new("bag"), ObjectInstance::new_stack("pebble", 5)];
        let (out, _) = execute(Command::PutIn { item: "pebble".into(), container: "locker".into() }, CLIENT, &mut state);
        assert_eq!(out, "You put a pebble in your locker.\n");
        assert_eq!(state.players[&CLIENT].locker[1].quantity, 6);
    }

    #[test]
    fn stacks_with_different_owners_stay_apart() {
        let mut state = make_state_with_locker();
        state.world.object_registry.get_mut("pebble").unwrap().flags = vec![ObjectFlag::Stackable];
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
        assert!(out.contains("Your locker is full"), "got: {out}");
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
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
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
        // fill the bag (capacity 5) with 5 pebbles
        for _ in 0..5 {
            state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("pebble"));
        }
        for _ in 0..5 {
            execute(Command::PutIn { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        }
        // One more pebble remains in inventory; try to put it in
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("pebble"));
        let (out, _) = execute(Command::PutIn { item: "pebble".to_string(), container: "bag".to_string() }, CLIENT, &mut state);
        assert!(out.contains("full"), "got: {out}");
    }

    // --- stacking (get / drop with qty) ---

    fn make_state_with_stackables() -> GameState {
        let mut state = make_state();

        state.world.object_registry.insert("scrap".to_string(), ObjectTemplate {
            id: "scrap".to_string(), names: vec!["scrap".to_string(), "scrap metal".to_string()],
            short: "scrap metal".to_string(), room_look: "Some scrap metal lies here.".to_string(),
            description: "Salvaged metal fragments.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Component,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![ObjectFlag::Stackable, ObjectFlag::Salvaged], value: 2,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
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

    // --- equip (wield / wear / remove / equipment) ---

    fn make_state_with_equip_items() -> GameState {
        let mut state = make_state();
        let registry = &mut state.world.object_registry;

        registry.insert("knife".to_string(), ObjectTemplate {
            id: "knife".to_string(), names: vec!["knife".to_string()],
            short: "a hunting knife".to_string(), room_look: String::new(),
            description: "A sturdy hunting knife.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Weapon,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 10, equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        registry.insert("baton".to_string(), ObjectTemplate {
            id: "baton".to_string(), names: vec!["baton".to_string()],
            short: "a stun baton".to_string(), room_look: String::new(),
            description: "A Corporate-issue stun baton.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Weapon,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 30, equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        registry.insert("vest".to_string(), ObjectTemplate {
            id: "vest".to_string(), names: vec!["vest".to_string()],
            short: "a corporate vest".to_string(), room_look: String::new(),
            description: "Standard Corporate body armor.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Armor,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 50, equip_slot: Some(EquipSlot::Torso), health_restore: 0, consume_message: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        registry.insert("gloves".to_string(), ObjectTemplate {
            id: "gloves".to_string(), names: vec!["gloves".to_string()],
            short: "work gloves".to_string(), room_look: String::new(),
            description: "Worn leather work gloves.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Armor,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 5, equip_slot: Some(EquipSlot::Hands), health_restore: 0, consume_message: None, capacity: 0,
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

    fn give_gear(state: &mut GameState, items: &[(&str, &str, bool)]) {
        for (id, slot, two_handed) in items {
            let t = crate::mob::player::gear_tests::gear(id, slot, *two_handed);
            state.world.object_registry.insert(t.id.clone(), t);
            state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new(*id));
        }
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
        state.world.object_registry.get_mut("pack").unwrap().capacity = 5;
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

    // --- consume (eat / drink / use) ---

    fn make_state_with_consumables() -> GameState {
        let mut state = make_state();

        state.world.object_registry.insert("ration".to_string(), ObjectTemplate {
            id: "ration".to_string(), names: vec!["ration".to_string(), "ration bar".to_string()],
            short: "a ration bar".to_string(), room_look: String::new(),
            description: "A compressed food block.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Consumable,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 5,
            equip_slot: None, health_restore: 20, consume_message: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        state.world.object_registry.insert("stimpak".to_string(), ObjectTemplate {
            id: "stimpak".to_string(), names: vec!["stimpak".to_string()],
            short: "a stimpak".to_string(), room_look: String::new(),
            description: "An auto-injector loaded with coagulant and stimulant compounds.".to_string(),
            look:        None,
            read: None, category: ObjectCategory::Consumable,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 40,
            equip_slot: None, health_restore: 50, capacity: 0,
            consume_message: Some("The injector fires. Warmth spreads through your arm.".to_string()),
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });
        state.world.object_registry.insert("rock".to_string(), ObjectTemplate {
            id: "rock".to_string(), names: vec!["rock".to_string()],
            short: "a rock".to_string(), room_look: String::new(),
            description: "A grey rock.".to_string(), read: None,
            look:        None,
            category: ObjectCategory::Component,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, capacity: 0,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        });

        let inv = &mut state.players.get_mut(&CLIENT).unwrap().inventory;
        inv.push(ObjectInstance::new("ration"));
        inv.push(ObjectInstance::new("stimpak"));
        inv.push(ObjectInstance::new("rock"));
        state
    }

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

    // --- enter_fixture ---

    #[test]
    fn enter_moves_player_into_room() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID));
    }

    #[test]
    fn enter_from_room_returns_already_inside() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        let (out, _) = execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert!(out.contains("already inside"));
    }

    #[test]
    fn enter_with_no_fixture_returns_error() {
        let mut state = make_state();
        // Area 1 has no gateway fixture.
        let (out, _) = execute(Command::Enter(Direction::North), CLIENT, &mut state);
        assert!(out.contains("nothing to enter"));
    }

    // --- containers, quantities and stacks ---

    fn plain_template(id: &str, capacity: u32) -> ObjectTemplate {
        ObjectTemplate {
            id: id.to_string(), names: vec![id.to_string()],
            short: format!("a {id}"), room_look: String::new(),
            description: String::new(), read: None,
            look:        None,
            category: ObjectCategory::Component,
            weight: Default::default(), bulk: Default::default(), material: Default::default(),
            flags: vec![], value: 0,
            equip_slot: None, health_restore: 0, consume_message: None, capacity,
            state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        }
    }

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
        state.world.object_registry.insert("sack".to_string(), plain_template("sack", 5));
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

    // --- gateways and visits ---

    #[test]
    fn teleport_forgets_the_area_a_building_was_entered_from() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().last_area = Some(start_loc());
        teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].last_area, None);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
    }

    #[test]
    fn leaving_a_building_ignores_a_remembered_area_that_no_longer_exists() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().last_area =
            Some(PlayerLocation::area(HexCoord::new(7, 7), 9));
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
    }

    #[test]
    fn leaving_by_a_different_gate_steps_out_at_that_gate() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().last_area = Some(start_loc());
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        execute(Command::Go(Direction::South), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
        assert_eq!(state.players[&CLIENT].last_area, None);
    }

    #[test]
    fn validate_reports_area_gateway_reached_only_by_up_or_down() {
        let mut state = make_state();
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("down".to_string());
        let errors = state.world.validate();
        assert!(errors.iter().any(|e| e.contains("'gate' uses 'down'")), "{errors:?}");
    }

    #[test]
    fn gateway_found_behind_other_objects() {
        let mut state = make_state();
        state.world.object_registry.insert("rubble".to_string(), plain_template("rubble", 0));
        let area2 = AreaRef { zone: HexCoord::new(0, 0), area_id: 2 };
        let objects = &mut state.world.get_area_mut(area2).unwrap().objects;
        objects.insert(0, ObjectInstance::new("rubble"));
        objects.insert(0, ObjectInstance::new("no_such_template"));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID));
    }

    #[test]
    fn gateway_with_misspelled_direction_matches_nothing() {
        let mut state = make_state();
        state.world.object_registry.get_mut("gate").unwrap().direction = Some("nrth".to_string());
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let (out, _) = execute(Command::Go(Direction::West), CLIENT, &mut state);
        assert!(out.contains("can't go that way"), "got: {out}");
        assert!(state.world.validate().iter().any(|e| e.contains("unknown direction 'nrth'")));
    }

    #[test]
    fn walking_into_an_area_counts_a_visit() {
        let mut state = make_state();
        let area2 = AreaRef { zone: HexCoord::new(0, 0), area_id: 2 };
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert_eq!(state.world.get_area(area2).unwrap().evolution.visit_count, 1);
        execute(Command::Go(Direction::North), CLIENT, &mut state); // into the room
        execute(Command::Go(Direction::South), CLIENT, &mut state); // out through the gate
        assert_eq!(state.world.get_area(area2).unwrap().evolution.visit_count, 2);
    }

    // --- world validation ---

    #[test]
    fn validate_reports_gateway_to_missing_room() {
        let mut state = make_state();
        state.world.object_registry.get_mut("gate").unwrap().connects_to_room = Some(999);
        let errors = state.world.validate();
        assert!(errors.iter().any(|e| e.contains("gateway 'gate' leads to missing room 999")), "{errors:?}");
    }

    #[test]
    fn validate_reports_unknown_mob_spawn() {
        let mut state = make_state();
        state.world.get_area_mut(AreaRef { zone: HexCoord::new(0, 0), area_id: 1 }).unwrap()
            .mob_spawns.push("ghost".to_string());
        let errors = state.world.validate();
        assert!(errors.iter().any(|e| e.contains("spawns unknown mob 'ghost'")), "{errors:?}");
    }

    #[test]
    fn validate_reports_room_exit_through_a_non_gateway() {
        let mut state = make_state();
        state.world.object_registry.insert("rubble".to_string(), plain_template("rubble", 0));
        let area2 = AreaRef { zone: HexCoord::new(0, 0), area_id: 2 };
        state.world.get_area_mut(area2).unwrap().objects.push(ObjectInstance::new("rubble"));
        let room = state.world.get_room_mut(ROOM_ID).unwrap();
        for dest in room.exits.values_mut() {
            if let ExitDestination::Fixture(f) = dest {
                f.fixture_id = "rubble".to_string();
            }
        }
        let errors = state.world.validate();
        assert!(errors.iter().any(|e| e.contains("'rubble' is not a gateway")), "{errors:?}");
    }

    // --- last_area tracking ---

    #[test]
    fn last_area_set_on_auto_enter() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let area2_loc = PlayerLocation::area(HexCoord::new(0, 0), 2);
        execute(Command::Go(Direction::North), CLIENT, &mut state); // no north exit → auto-enter
        assert_eq!(state.players[&CLIENT].last_area, Some(area2_loc));
    }

    #[test]
    fn exit_room_via_fixture_returns_to_last_area() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let area2_loc = PlayerLocation::area(HexCoord::new(0, 0), 2);
        execute(Command::Go(Direction::North), CLIENT, &mut state); // no north exit → enter room
        execute(Command::Go(Direction::South), CLIENT, &mut state); // exit via fixture
        assert_eq!(state.players[&CLIENT].core.location, area2_loc);
        assert_eq!(state.players[&CLIENT].last_area, None); // consumed
    }

    // --- teleport ---

    #[test]
    fn teleport_to_valid_room() {
        let mut state = make_state();
        let out = teleport(PlayerLocation::room(ROOM_ID), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, PlayerLocation::room(ROOM_ID));
        assert!(!out.contains("No room"));
    }

    #[test]
    fn teleport_to_missing_room_returns_error() {
        let mut state = make_state();
        let out = teleport(PlayerLocation::room(999), CLIENT, &mut state);
        assert!(out.contains("No room"));
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    #[test]
    fn teleport_to_valid_area() {
        let mut state = make_state();
        let dest = PlayerLocation::area(HexCoord::new(0, 0), 2);
        teleport(dest, CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, dest);
    }

    #[test]
    fn teleport_to_missing_area_returns_error() {
        let mut state = make_state();
        let out = teleport(PlayerLocation::area(HexCoord::new(9, 9), 99), CLIENT, &mut state);
        assert!(out.contains("No area"));
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
    }

    // --- persistence snapshots ---

    #[test]
    fn home_snapshot_keeps_equipment_and_inventory() {
        let mut state = make_state_with_equip_items();
        execute(Command::Wield("knife".to_string()), CLIENT, &mut state);
        state.players.get_mut(&CLIENT).unwrap().core.health = 40;
        let home = PlayerLocation::room(ROOM_ID);

        let snap = state.snapshot_character_at_home(CLIENT, home).unwrap();
        assert_eq!(snap.location, home);
        assert_eq!(snap.health, snap.max_health);
        assert!(snap.last_area.is_none());
        assert_eq!(snap.equipment.main_hand.as_ref().unwrap().template_id, "knife");
        assert!(snap.inventory.iter().any(|o| o.template_id == "baton"));
    }

    #[test]
    fn client_for_character_finds_online_player() {
        let state = make_state();
        assert_eq!(state.client_for_character("tester"), Some(CLIENT));
        assert_eq!(state.client_for_character("nobody"), None);
    }

    #[test]
    fn transfer_player_keeps_live_state() {
        let mut state = make_state();
        state.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("scrap"));
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let loc = state.players[&CLIENT].core.location;

        assert!(state.transfer_player(CLIENT, 7));
        assert!(!state.players.contains_key(&CLIENT));
        let p = &state.players[&7];
        assert_eq!(p.core.id, 7);
        assert_eq!(p.core.location, loc);
        assert_eq!(p.inventory[0].template_id, "scrap");
        assert_eq!(state.client_for_character("tester"), Some(7));
    }

    #[test]
    fn a_takeover_ends_edit_mode_and_delivers_what_was_held() {
        let mut state = make_state();
        state.editing.insert(CLIENT, vec!["tall".into()]);
        state.push_outbox(CLIENT, "Brin waves.\n".into());
        assert!(state.take_outbox().is_empty());
        assert!(state.transfer_player(CLIENT, 7));
        assert!(state.editing.is_empty() && state.held.is_empty());
        assert_eq!(state.take_outbox(), vec![(7, "Brin waves.\n".to_string())]);
    }

    #[test]
    fn forgetting_a_character_drops_its_description_state() {
        let mut state = make_state();
        state.describe_times.insert("gone".into(), vec![1, 2, 3]);
        state.ai_busy.insert("gone".into());
        state.proposals.insert("gone".into(), crate::describe::Proposal { facts: None, text: None });
        state.describe_times.insert("kept".into(), vec![1]);
        state.forget_character("gone");
        assert!(state.proposals.is_empty() && state.ai_busy.is_empty());
        assert_eq!(state.describe_times.keys().collect::<Vec<_>>(), vec!["kept"]);
    }

    #[test]
    fn transfer_player_refuses_occupied_or_missing() {
        let mut state = make_state();
        state.add_player(5, "other", "Other", start_loc());
        assert!(!state.transfer_player(CLIENT, 5));
        assert!(!state.transfer_player(99, 6));
        assert!(!state.transfer_player(CLIENT, CLIENT));
        assert!(state.players.contains_key(&CLIENT));
    }

    #[test]
    fn home_snapshot_unknown_client_is_none() {
        let state = make_state();
        assert!(state.snapshot_character_at_home(99, PlayerLocation::room(ROOM_ID)).is_none());
    }

    #[test]
    fn capture_world_records_floor_objects() {
        let mut state = make_state();
        state.world.rooms.get_mut(&ROOM_ID).unwrap().objects.push(ObjectInstance::new("scrap"));
        let mut save = WorldSave::default();
        state.capture_world(&mut save);

        assert_eq!(save.room_objects[&ROOM_ID][0].template_id, "scrap");
        assert_eq!(save.area_objects["0:0:2"][0].template_id, "gate");
        assert!(save.area_objects["0:0:1"].is_empty());
    }

    // --- game clock and area evolution ---

    use crate::world::EvolutionStage;
    use crate::world::object::FixturePermanence;

    const GAME_DAY: u64 = crate::clock::GAME_SECS_PER_DAY;

    fn area2() -> AreaRef { AreaRef { zone: HexCoord::new(0, 0), area_id: 2 } }

    /// Moves the game clock so that "now" is `game_secs`.
    fn set_game_time(state: &mut GameState, game_secs: u64) {
        let unix_ms = unix_ms_now();
        state.clock = GameClock { unix_ms, game_secs, real_minutes_per_game_day: 120, seen_ms: unix_ms };
    }

    /// Also sets Coherence to 0, so holds run at their configured length.
    fn set_stage(state: &mut GameState, stage: EvolutionStage) {
        state.world.zones_mut().for_each(|z| z.coherence = 0);
        let evo = &mut state.world.get_area_mut(area2()).unwrap().evolution;
        evo.stage = stage;
        evo.stage_since = 0;
    }

    #[test]
    fn time_command_shows_the_game_day() {
        let mut state = make_state();
        set_game_time(&mut state, 13 * GAME_DAY + 14 * 3600 + 20 * 60);
        let (out, keep) = execute(Command::Time, CLIENT, &mut state);
        assert!(out.starts_with("It is mid-afternoon on day 14 (14:2"), "got: {out}");
        assert!(keep);
    }

    #[test]
    fn pacing_back_and_forth_marks_an_area() {
        let mut state = make_state();
        for _ in 0..5 {
            execute(Command::Go(Direction::North), CLIENT, &mut state);
            execute(Command::Go(Direction::South), CLIENT, &mut state);
        }
        let changed = state.tick();
        assert!(changed.contains(&(area2(), EvolutionStage::Marked)), "{changed:?}");
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let (out, _) = execute(Command::Look(None), CLIENT, &mut state);
        assert!(out.contains("Footprints and broken stems"), "got: {out}");
    }

    #[test]
    fn pristine_area_shows_no_stage_line() {
        let mut state = make_state();
        let (out, _) = execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert!(!out.contains("Footprints"), "got: {out}");
    }

    #[test]
    fn neglected_area_slides_back_on_tick() {
        let mut state = make_state();
        set_stage(&mut state, EvolutionStage::Path);
        set_game_time(&mut state, 4 * GAME_DAY);
        assert!(state.tick().is_empty());
        set_game_time(&mut state, 6 * GAME_DAY);
        assert_eq!(state.tick(), vec![(area2(), EvolutionStage::Marked)]);
    }

    #[test]
    fn permanent_fixture_holds_its_area() {
        let mut state = make_state();
        let gate = state.world.object_registry.get_mut("gate").unwrap();
        gate.permanence = Some(FixturePermanence::Permanent);
        gate.minimum_stage = Some(EvolutionStage::Footpath);
        set_stage(&mut state, EvolutionStage::Trail);
        set_game_time(&mut state, 500 * GAME_DAY);
        state.tick();
        assert_eq!(state.world.get_area(area2()).unwrap().evolution.stage, EvolutionStage::Footpath);
    }

    #[test]
    fn built_road_is_not_a_floor() {
        let mut state = make_state();
        let gate = state.world.object_registry.get_mut("gate").unwrap();
        gate.permanence = Some(FixturePermanence::Permanent);
        gate.minimum_stage = Some(EvolutionStage::Road);
        set_stage(&mut state, EvolutionStage::Road);
        set_game_time(&mut state, 121 * GAME_DAY);
        state.tick();
        assert_eq!(state.world.get_area(area2()).unwrap().evolution.stage, EvolutionStage::Trail);
    }

    #[test]
    fn degradable_fixture_sets_no_floor() {
        let mut state = make_state();
        let gate = state.world.object_registry.get_mut("gate").unwrap();
        gate.permanence = Some(FixturePermanence::Degradable);
        gate.minimum_stage = Some(EvolutionStage::Trail);
        set_stage(&mut state, EvolutionStage::Path);
        set_game_time(&mut state, 100 * GAME_DAY);
        state.tick();
        assert_eq!(state.world.get_area(area2()).unwrap().evolution.stage, EvolutionStage::Pristine);
    }

    #[test]
    fn capture_world_saves_evolution_and_clock() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let mut save = WorldSave::default();
        state.capture_world(&mut save);
        assert_eq!(save.area_evolution["0:0:2"].visit_count, 1);
        assert_eq!(save.clock, Some(state.clock));
    }

    #[test]
    fn area_info_reports_stage_and_progress() {
        let mut state = make_state();
        for _ in 0..3 {
            execute(Command::Go(Direction::North), CLIENT, &mut state);
            execute(Command::Go(Direction::South), CLIENT, &mut state);
        }
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let out = area_info(CLIENT, &state);
        assert!(out.contains("Stage:       Pristine"), "got: {out}");
        assert!(out.contains("4 total, 4 in the last 7 game days"), "got: {out}");
        assert!(out.contains("Next stage:  Marked at 5 recent visits (1 to go)"), "got: {out}");
        assert!(out.contains("Slide back:  —"), "got: {out}");
    }

    #[test]
    fn area_info_shows_a_pending_slide() {
        let mut state = make_state();
        set_stage(&mut state, EvolutionStage::Footpath);
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        set_game_time(&mut state, GAME_DAY);
        let out = area_info(CLIENT, &state);
        assert!(out.contains("Slide back:  traffic under 30; due day 11, 00:00"),
            "pending even before the next tick; got: {out}");
    }

    #[test]
    fn area_info_shows_an_area_held_by_a_fixture() {
        let mut state = make_state();
        let gate = state.world.object_registry.get_mut("gate").unwrap();
        gate.permanence = Some(FixturePermanence::Permanent);
        gate.minimum_stage = Some(EvolutionStage::Footpath);
        set_stage(&mut state, EvolutionStage::Footpath);
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        set_game_time(&mut state, 50 * GAME_DAY);
        let out = area_info(CLIENT, &state);
        assert!(out.contains("Stage:       Footpath"), "got: {out}");
        assert!(out.contains("held here by a permanent fixture"), "got: {out}");
    }

    #[test]
    fn zone_coherence_speeds_the_slide() {
        let mut state = make_state();
        set_stage(&mut state, EvolutionStage::Path);
        state.world.zones_mut().for_each(|z| z.coherence = 100);
        set_game_time(&mut state, 5 * GAME_DAY / 2);
        assert_eq!(state.tick(), vec![(area2(), EvolutionStage::Marked)]);
    }

    #[test]
    fn area_info_needs_an_outdoor_area() {
        let mut state = make_state();
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        assert!(area_info(CLIENT, &state).contains("only works in an outdoor area"));
    }

    // --- paging and screen preferences ---

    fn help_paged(state: &mut GameState) -> String {
        let (out, _) = execute(Command::Help(None), CLIENT, state);
        state.page(CLIENT, format!("{out}\n{{c}}>{{/}} "))
    }

    #[test]
    fn help_pauses_at_more_and_enter_continues() {
        let mut state = make_state();
        state.reported_windows.insert(CLIENT, (80, 21));
        let first = help_paged(&mut state);
        assert_eq!(first.lines().count(), 21, "20 lines plus the --More-- line");
        assert!(first.ends_with(crate::pager::MORE_PROMPT));
        let mut pages = 1;
        let mut last = first;
        while last.ends_with(crate::pager::MORE_PROMPT) {
            last = state.more_input(CLIENT, "").expect("another page");
            pages += 1;
        }
        assert!(pages >= 3, "help spans several pages at 20 lines: {pages}");
        assert!(last.ends_with("{c}>{/} "), "last page ends with the prompt");
        assert!(state.more_input(CLIENT, "").is_none(), "nothing left");
    }

    #[test]
    fn q_stops_paging_and_other_input_runs_as_a_command() {
        let mut state = make_state();
        help_paged(&mut state);
        assert_eq!(state.more_input(CLIENT, "Q").as_deref(), Some("{c}>{/} "));
        assert!(state.more.is_empty());
        help_paged(&mut state);
        assert_eq!(state.more_input(CLIENT, "look"), None);
        assert!(state.more.is_empty(), "the rest is dropped");
    }

    #[test]
    fn input_without_pending_pages_is_a_command() {
        let mut state = make_state();
        assert_eq!(state.more_input(CLIENT, ""), None);
        assert_eq!(state.more_input(CLIENT, "look"), None);
    }

    #[test]
    fn bare_q_never_quits() {
        let mut state = make_state();
        help_paged(&mut state);
        assert_eq!(state.more_input(CLIENT, "q").as_deref(), Some("{c}>{/} "));
        assert_eq!(state.more_input(CLIENT, "q").as_deref(), Some("Nothing to page. Type 'quit' to leave.\n{c}>{/} "),
            "a second q is not read as quit");
        assert_eq!(state.more_input(CLIENT, "quit"), None, "quit still works");
    }

    fn pref(state: &mut GameState, input: &str) -> String {
        execute(crate::commands::parse(input).unwrap(), CLIENT, state).0
    }

    #[test]
    fn bare_pref_lists_every_preference() {
        let mut state = make_state();
        state.reported_windows.insert(CLIENT, (100, 41));
        let out = pref(&mut state, "pref");
        assert!(out.contains("pagelength  40 lines (your client reports 41)"), "got: {out}");
        assert!(out.contains("pagewidth   100 characters (your client reports 100)"), "got: {out}");
    }

    #[test]
    fn pref_with_a_name_shows_details() {
        let mut state = make_state();
        let out = pref(&mut state, "pref pagelength");
        assert!(out.starts_with("pagelength: 23 lines (default; your client did not report a size)"), "got: {out}");
        assert!(out.contains("Values: 10-200, off"), "got: {out}");
    }

    #[test]
    fn pref_sets_page_length_and_auto_clears_it() {
        let mut state = make_state();
        state.reported_windows.insert(CLIENT, (100, 41));
        let out = pref(&mut state, "pref pagelength 15");
        assert_eq!(out, "pagelength is now 15 lines (your setting).\n");
        assert_eq!(state.snapshot_character(CLIENT).unwrap().preferred_page_length, Some(15));
        let out = pref(&mut state, "pref pagelength auto");
        assert_eq!(out, "pagelength is now 40 lines (your client reports 41).\n");
    }

    #[test]
    fn pref_accepts_a_unique_prefix() {
        let mut state = make_state();
        assert!(pref(&mut state, "pref pagew 120").starts_with("pagewidth is now 120"));
        let out = pref(&mut state, "pref page");
        assert!(out.contains("could mean pagelength or pagewidth"), "got: {out}");
    }

    #[test]
    fn pref_rejects_unknown_names_and_bad_values() {
        let mut state = make_state();
        assert!(pref(&mut state, "pref colour").contains("no preference called 'colour'"));
        let out = pref(&mut state, "pref pagelength 5");
        assert_eq!(out, "5 is not allowed. pagelength takes: 10-200, off (never pause), auto (fit your client's window).\n");
        assert!(pref(&mut state, "pref pagewidth off").contains("off is not allowed"));
        assert_eq!(state.snapshot_character(CLIENT).unwrap().preferred_page_width, None, "unchanged");
    }

    #[test]
    fn pagelength_off_disables_paging() {
        let mut state = make_state();
        assert_eq!(pref(&mut state, "pref pagelength off"), "pagelength is now off (your setting).\n");
        assert!(!help_paged(&mut state).ends_with(crate::pager::MORE_PROMPT));
    }

    #[test]
    fn pagewidth_counts_wrapped_lines() {
        let mut state = make_state();
        pref(&mut state, "pref pagewidth 40");
        assert_eq!(state.snapshot_character(CLIENT).unwrap().preferred_page_width, Some(40));
        let long_lines: String = (0..12).map(|_| format!("{}\n", "x".repeat(80))).collect();
        let page = state.page(CLIENT, long_lines);
        assert_eq!(page.lines().count(), 12, "11 lines of 2 rows each fit the 23-row page, then --More--");
    }

    #[test]
    fn unusable_height_report_is_labelled_as_the_default() {
        let mut state = make_state();
        state.reported_windows.insert(CLIENT, (80, 1));
        let out = pref(&mut state, "pref");
        assert!(out.contains("23 lines (default; your client did not report a size)"), "got: {out}");
    }

    #[test]
    fn leaving_clears_pending_pages() {
        let mut state = make_state();
        help_paged(&mut state);
        state.remove_player(CLIENT);
        assert!(state.more.is_empty());
    }
}
