use std::collections::HashMap;

use rand::SeedableRng;
use rand::rngs::StdRng;

use crate::commands::{Command, OHelpQuery};
use crate::creation::CreationConfig;
use crate::clock::{describe_time, format_game_time, unix_ms_now, GameClock, TimeConfig};
use crate::faction::Faction;
use crate::pager;
use crate::events::Route;
use crate::world::object::{best_match, Volume, EquipSlot, Material, ObjectCategory, ObjectFlag, ObjectTemplate, Weight};
use crate::world::AreaRef;
use crate::mob::{MobCore, MonsterInstance, Player};
use crate::world::MonsterTemplate;
use crate::color::escape_player_text;
use crate::persist::{CharacterSave, WorldSave};
use crate::world::{Area, Direction, ExitDestination, HexCoord, ObjectInstance, ObjectRegistry, PlayerLocation, World};
use crate::world::mob_gen;
use crate::world::evolution::stage_line;
use crate::world::fixture_floor;

mod admin;
mod blaze;
mod combat;
mod comms;
mod containers;
mod ecology;
mod economy;
mod equipment;
mod items;
mod look;
mod movement;
mod ohelp;
mod prompt;
mod skills;
mod stats;
mod group;
pub mod roles;
pub mod set;
mod search;
mod study;
mod learn;
pub mod teaching;
pub mod training;
#[cfg(test)]
mod test_support;

pub use admin::{builder_report, event_log};
pub use blaze::{on_reply as on_blaze_reply, tick_blazes};
pub use combat::{any_fighting, check_aggro, tick_combat, COMBAT_PULSE_SECS};
pub use prompt::render_prompt;
pub use look::{area_info, describe_location};

/// Restores player-blazed outdoor areas into `world` and re-links return exits.
pub fn restore_blazed_areas_into(world: &mut World, saved: Vec<crate::persist::SavedArea>) {
    for sa in saved {
        let new_ref = AreaRef { zone: sa.zone, area_id: sa.id };
        let exits = sa.exits.clone();
        let Some(zone) = world.get_zone_mut(sa.zone) else { continue };
        if zone.get_area(sa.id).is_none() {
            zone.add_area(Area {
                id: sa.id,
                name: sa.name,
                description: sa.description,
                exits: sa.exits,
                stride: sa.stride,
                offset: sa.offset,
                generated: true,
                ..Area::default()
            });
        }
        for (dir, target) in exits {
            if let Some(tz) = world.get_zone_mut(target.zone)
                && let Some(ta) = tz.get_area_mut(target.area_id)
            {
                ta.exits.entry(dir.opposite()).or_insert(new_ref);
            }
        }
    }
}
pub use movement::{goto_player, teleport};
use comms::*;
use containers::*;
use equipment::*;
use items::*;
use look::*;
use movement::*;
use ohelp::*;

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
    /// Remote IP address of each connected client (raw, including loopback).
    pub client_ips: HashMap<u32, std::net::IpAddr>,
    /// Output still waiting behind a --More-- prompt, by client id.
    pub more: HashMap<u32, String>,
    pub creation: CreationConfig,
    pub stats_cfg: crate::stats::StatsConfig,
    pub skills_cfg: crate::skills::SkillsConfig,
    pub roles: crate::roles::Roles,
    /// Where `role` and admin commands save roles and read/write account,
    /// character and player files; tests point these at a temporary folder.
    pub roles_path: std::path::PathBuf,
    pub chars_dir: std::path::PathBuf,
    pub accounts_dir: std::path::PathBuf,
    pub players_dir: std::path::PathBuf,
    pub help_topics: crate::help::HelpTopics,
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
    /// In-progress `blaze` trail-clearing actions waiting on beats and/or AI.
    pub pending_blazes: HashMap<String, blaze::PendingBlaze>,
    /// When each character last asked for descriptions (unix ms), for the rate limit.
    pub describe_times: HashMap<String, Vec<u64>>,
    /// Players typing facts line by line for `describe edit`, with the lines so far.
    pub editing: HashMap<u32, Vec<String>>,
    /// Messages for players who are editing, delivered when they finish.
    pub held: HashMap<u32, Vec<String>>,
    /// Recent skill gains by character id, kept across logins so logging out
    /// does not cut a cooldown short.
    pub recent: HashMap<String, training::Recent>,
    /// Hidden objects each character has found, by character id then object
    /// id. Not saved: after a restart they must be found again.
    found: HashMap<String, std::collections::HashSet<String>>,
    /// Each character's last search: where and when, for the search cooldown.
    searched: HashMap<String, (PlayerLocation, std::time::Instant)>,
    /// Lines for a player that belong after their command's output, such as
    /// a skill gain from walking into a place; `execute` adds them.
    pub notes: HashMap<u32, Vec<String>>,
    pub groups: group::Groups,
    pub lessons: teaching::Lessons,
    pub events: crate::events::Events,
    /// Where each NPC is, sorted by id.
    pub npcs: Vec<crate::npcs::NpcInstance>,
    /// Defeated creature corpses lying in the world until skinned.
    pub corpses: Vec<crate::persist::Corpse>,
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
            client_ips: HashMap::new(),
            more: HashMap::new(),
            creation: CreationConfig::default(),
            stats_cfg: crate::stats::StatsConfig::default(),
            skills_cfg: crate::skills::SkillsConfig::default(),
            roles: crate::roles::Roles::starting(),
            roles_path: data_path(crate::roles::ROLES_FILE),
            chars_dir: data_path(crate::persist::CHARS_DIR),
            accounts_dir: data_path(crate::persist::ACCOUNTS_DIR),
            players_dir: data_path(crate::persist::PLAYERS_DIR),
            help_topics: crate::help::HelpTopics::default(),
            gmcp_out: Vec::new(),
            gmcp_views: HashMap::new(),
            gmcp_clients: std::collections::HashSet::new(),
            ai: crate::ai::AiConfig::default(),
            ai_queue: Vec::new(),
            ai_busy: std::collections::HashSet::new(),
            proposals: HashMap::new(),
            pending_blazes: HashMap::new(),
            describe_times: HashMap::new(),
            editing: HashMap::new(),
            held: HashMap::new(),
            recent: HashMap::new(),
            found: HashMap::new(),
            searched: HashMap::new(),
            notes: HashMap::new(),
            groups: group::Groups::default(),
            lessons: teaching::Lessons::default(),
            events: crate::events::Events::standard(),
            npcs: Vec::new(),
            corpses: Vec::new(),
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
        crate::describe::prune(self, unix_ms_now());
        let now = self.clock.now();
        for id in self.world.decay_dropped(now, crate::clock::game_days(self.time_cfg.dropped_item_game_days)) {
            self.forget_found(&id);
        }
        let changed = self.world.update_evolution(now, &self.time_cfg.evolution);
        ecology::tick_ecology(self, self.time_cfg.tick_seconds as f64);
        // Recovery tick: resting and sleeping restore HP, stamina and Composure faster.
        for p in self.players.values_mut() {
            let max_sp = p.max_stamina(&self.stats_cfg);
            let (sp_gain, hp_gain, comp_gain) = match p.posture {
                crate::mob::player::Posture::Sleeping => (12, 5, 2.5_f32),
                crate::mob::player::Posture::Resting  => (6, 2, 1.0_f32),
                crate::mob::player::Posture::Standing => {
                    if p.combat_target.is_some() { (1, 0, 0.0_f32) } else { (2, 0, 0.0_f32) }
                }
            };
            p.stats.stamina = (p.stats.stamina + sp_gain).min(max_sp);
            if hp_gain > 0 {
                p.core.health = (p.core.health + hp_gain).min(p.core.max_health);
            }
            if comp_gain > 0.0 {
                p.stats.composure = (p.stats.composure + comp_gain).min(100.0);
            }
        }
        changed
    }

    pub fn push_outbox(&mut self, client_id: u32, text: String) {
        self.outbox.push((client_id, text));
    }

    /// Drains and returns all messages queued for delivery to clients other
    /// than the acting player. Called by the connection layer after execute().
    pub fn take_outbox(&mut self) -> Vec<(u32, String)> {
        for (id, lines) in std::mem::take(&mut self.notes) {
            self.outbox.extend(lines.into_iter().map(|l| (id, l)));
        }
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
    /// re-register them in generated_mob_templates for future saves. A builder's
    /// template with the same id wins: the saved one is dropped.
    pub fn restore_generated_mobs(&mut self, templates: HashMap<String, MonsterTemplate>) {
        for (id, tmpl) in templates {
            if self.world.mob_registry.contains_key(&id) {
                eprintln!("Dropped saved generated creature '{id}': the world data has a creature with that id");
                continue;
            }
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

    /// Whether a connected player's roles allow `perm`.
    pub fn can(&self, client_id: u32, perm: crate::roles::Perm) -> bool {
        self.players.get(&client_id).is_some_and(|p| self.roles.allows(&p.roles, perm))
    }

    /// The names of the players in a place other than `viewer`, sorted.
    pub(crate) fn players_at(&self, loc: PlayerLocation, viewer: u32) -> Vec<String> {
        let mut names: Vec<String> = self.players.iter()
            .filter(|(id, p)| **id != viewer && p.core.location == loc)
            .map(|(_, p)| p.core.name.clone())
            .collect();
        names.sort();
        names
    }

    /// The people and creatures in a place as `viewer` sees them, as room
    /// lines: NPCs, then other players, then creatures.
    fn mob_lines_at(&self, loc: PlayerLocation, viewer: u32) -> Vec<String> {
        let mut creatures: Vec<String> = self.monsters.values()
            .filter(|m| !m.dead && m.core.location == loc)
            .filter_map(|m| self.world.mob_registry.get(&m.template_id))
            .map(|tmpl| tmpl.room_look.clone())
            .collect();
        creatures.sort();
        let mut corpse_lines: Vec<String> = self.corpses.iter()
            .filter(|c| c.location == loc)
            .map(|c| format!("{{K}}The corpse of {} lies here.{{/}}", c.name))
            .collect();
        corpse_lines.sort();
        let player_lines = self.players.iter()
            .filter(|(id, p)| **id != viewer && p.core.location == loc)
            .map(|(_, p)| match p.posture {
                crate::mob::player::Posture::Sleeping => format!("{} is sleeping here.", p.core.name),
                crate::mob::player::Posture::Resting  => format!("{} is resting here.", p.core.name),
                crate::mob::player::Posture::Standing => format!("{} is here.", p.core.name),
            });
        let mut lines = crate::npcs::room_lines(self, loc);
        lines.extend(player_lines);
        lines.extend(creatures);
        lines.extend(corpse_lines);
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
        self.groups.rekey(from, to);
        self.lessons.rekey(from, to);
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

    /// Sends an event alert to every online player with the `events` permission,
    /// except `exclude_client`.
    pub fn alert_events(&mut self, exclude_client: u32, text: &str) {
        let recipients: Vec<u32> = self.players.keys().copied()
            .filter(|&id| id != exclude_client && self.can(id, crate::roles::Perm::Events))
            .collect();
        for id in recipients {
            self.push_outbox(id, text.to_string());
        }
    }

    pub fn remove_player(&mut self, client_id: u32) {
        self.leave_group(client_id, "they are gone");
        if let Some((place, name, char_id)) = self.players.get(&client_id)
            .map(|p| (p.core.location, p.core.name.clone(), p.character_id.clone()))
        {
            let account = crate::persist::load_character(&self.chars_dir, &char_id)
                .map_or_else(|| "unknown".to_string(), |c| c.account_id);
            let ip = self.client_ips.get(&client_id).map_or_else(|| "unknown".to_string(), |a| a.to_string());
            let alert = format!("{{Y}}[EVENT]{{/}} Logout: {{C}}{name}{{/}} (account: {account}, ip: {ip})\n");
            self.alert_events(client_id, &alert);
            let ev = crate::events::Event::player(crate::events::EventKind::Logout, client_id, place);
            crate::events::happened(self, [ev]);
        }
        if let Some(p) = self.players.remove(&client_id) {
            self.proposals.remove(&p.character_id);
            let cooldown = std::time::Duration::from_secs(self.skills_cfg.training.gain.cooldown_secs);
            let minute = unix_ms_now() / 60_000;
            if self.recent.get(&p.character_id).is_some_and(|r| r.idle_for(cooldown, minute)) {
                self.recent.remove(&p.character_id);
            }
        }
        self.editing.remove(&client_id);
        self.held.remove(&client_id);
        self.more.remove(&client_id);
    }

    /// Forgets every connection when the gateway is lost. A new gateway numbers
    /// its clients from 1 again, so nothing keyed by client may survive.
    pub fn drop_all_connections(&mut self) {
        self.players.clear();
        self.more.clear();
        self.reported_windows.clear();
        self.client_ips.clear();
        self.gmcp_views.clear();
        self.gmcp_clients.clear();
        self.gmcp_out.clear();
        self.editing.clear();
        self.held.clear();
        self.notes.clear();
        self.outbox.clear();
        self.proposals.clear();
        self.pending_blazes.clear();
        self.groups = Default::default();
        self.lessons = Default::default();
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
            preferred_page_length: p.preferred_page_length,
            preferred_page_width:  p.preferred_page_width,
            prompt:     p.prompt.clone(),
            bank_balance: p.bank_balance,
            locker:     p.locker.clone(),
            description: p.description.clone(),
            description_facts: p.description_facts.clone(),
            description_tries: p.description_tries,
            npc_history: p.npc_history.clone(),
            stats:      Some(p.stats.clone()),
            skills:     Some(p.skills.with(&p.unknown_skills)),
            study:      p.study,
            taught:     p.taught.clone(),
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
        p.preferred_page_length = cs.preferred_page_length;
        p.preferred_page_width  = cs.preferred_page_width;
        p.prompt = cs.prompt.clone();
        p.bank_balance = cs.bank_balance;
        p.locker    = cs.locker.clone();
        p.description = cs.description.clone();
        p.description_facts = cs.description_facts.clone();
        p.description_tries = cs.description_tries;
        p.npc_history = cs.npc_history.clone();
    }

    /// Snapshot for a reboot-refresh: the player is sent to `home` at full health,
    /// keeping everything they carry and wear.
    pub fn snapshot_character_at_home(&self, client_id: u32, home: PlayerLocation) -> Option<CharacterSave> {
        let mut snap = self.snapshot_character(client_id)?;
        snap.location  = home;
        snap.health    = snap.max_health;
        if let (Some(stats), Some(p)) = (snap.stats.as_mut(), self.players.get(&client_id)) {
            stats.stamina = p.max_stamina(&self.stats_cfg);
        }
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
        // Live creatures are persisted so ages, stages, cooldowns and lineage
        // survive restarts (with no offline aging).
        save.monsters = self.monsters.values()
            .filter(|m| !m.dead)
            .map(|m| crate::persist::SavedMonster {
                id: m.id,
                template_id: m.template_id.clone(),
                location: m.core.location,
                health: m.core.health,
                max_health: m.core.max_health,
                age_game_secs: m.age_game_secs,
                stage: m.stage,
                mate_cooldown_game_secs: m.mate_cooldown_game_secs,
                parent_ids: m.parent_ids.clone(),
                stats: Some(m.stats),
                memory: m.memory.clone(),
                main_hand: m.equipment.main_hand.clone(),
            })
            .collect();
        save.monsters.sort_by_key(|m| m.id);
        save.corpses = self.corpses.clone();
        save.blazed_areas = self.world.zones()
            .flat_map(|z| {
                let coord = z.coord;
                z.areas().filter(|a| a.generated).map(move |a| crate::persist::SavedArea {
                    zone: coord,
                    id: a.id,
                    name: a.name.clone(),
                    description: a.description.clone(),
                    stride: a.stride,
                    offset: a.offset,
                    exits: a.exits.clone(),
                })
            })
            .collect();
        save.blazed_areas.sort_by_key(|a| (a.zone.q, a.zone.r, a.id));
        save.generated_mob_templates = self.generated_mob_templates.iter()
            .filter(|(id, _)| self.monsters.values().any(|m| &m.template_id == *id))
            .map(|(id, t)| (id.clone(), t.clone()))
            .collect();
        save.clock = Some(self.clock);
    }

    /// Restores player-blazed outdoor areas and re-links their return exits.
    pub fn restore_blazed_areas(&mut self, saved: Vec<crate::persist::SavedArea>) {
        restore_blazed_areas_into(&mut self.world, saved);
    }

    /// Restores live creatures from `state.json`, dropping any whose template
    /// is no longer registered.
    pub fn restore_monsters(&mut self, saved: Vec<crate::persist::SavedMonster>) {
        if saved.is_empty() {
            return;
        }
        self.monsters.clear();
        for sm in saved {
            let Some(tmpl) = self.world.mob_registry.get(&sm.template_id).cloned() else { continue };
            let mut inst = if sm.parent_ids.is_empty() {
                MonsterInstance::spawn(sm.id, &tmpl, sm.location)
            } else {
                MonsterInstance::spawn_offspring(sm.id, &tmpl, sm.location, sm.parent_ids)
            };
            inst.stage = sm.stage;
            inst.core.name = sm.stage.display_name(&tmpl.short);
            inst.core.max_health = sm.max_health.max(1);
            inst.core.health = sm.health.clamp(1, inst.core.max_health);
            inst.age_game_secs = sm.age_game_secs;
            inst.mate_cooldown_game_secs = sm.mate_cooldown_game_secs;
            if let Some(stats) = sm.stats {
                inst.stats = stats;
            }
            inst.memory = sm.memory;
            inst = inst.dressed(&tmpl, &self.world.object_registry);
            if let Some(weapon) = sm.main_hand {
                inst.equipment.main_hand = Some(weapon);
            }
            self.monsters.insert(sm.id, inst);
        }
    }

    /// Restores unskinned corpses from `state.json`.
    pub fn restore_corpses(&mut self, saved: Vec<crate::persist::Corpse>) {
        self.corpses = saved;
    }
}

/// `execute`, but a panic in a command is logged and the game carries on.
/// The trade-off: a command stopped halfway may leave its change half made,
/// and the next save keeps it; without this, the panic ends the game and
/// every player loses everything since the last save.
pub fn execute_caught(cmd: Command, client_id: u32, state: &mut GameState) -> (String, bool) {
    caught_reply(client_id, state, |state| execute(cmd, client_id, state))
}

fn caught_reply(client_id: u32, state: &mut GameState, f: impl FnOnce(&mut GameState) -> (String, bool)) -> (String, bool) {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(state))) {
        Ok(reply) => reply,
        Err(_) => {
            eprintln!("PANIC in a command from client {client_id}; the game carries on");
            state.notes.remove(&client_id);
            ("Something went wrong and that command did not finish. It has been logged.\n".to_string(), true)
        }
    }
}

/// `exit` quits outdoors. Inside a building it usually means "leave the
/// building", so there it stays `Exit` and only names the way out.
pub fn resolve_exit(cmd: Command, client_id: u32, state: &GameState) -> Command {
    let indoors = state.players.get(&client_id)
        .is_some_and(|p| matches!(p.core.location, PlayerLocation::Room { .. }));
    match cmd {
        Command::Exit if !indoors => Command::Quit,
        other => other,
    }
}

fn way_out(client_id: u32, state: &GameState) -> String {
    let room = state.players.get(&client_id).and_then(|p| match p.core.location {
        PlayerLocation::Room { room_id } => state.world.get_room(room_id),
        _ => None,
    });
    let mut out: Vec<String> = room.map(|r| r.exits.iter()
        .filter(|(_, dest)| matches!(dest, crate::world::hex::ExitDestination::Fixture(_)))
        .map(|(dir, _)| dir.to_string())
        .collect()).unwrap_or_default();
    out.sort();
    let walk = match out.as_slice() {
        [] => "Find a way out through the rooms".to_string(),
        [one] => format!("The way out is {one}"),
        many => format!("The ways out are {}", many.join(", ")),
    };
    format!("You are inside a building. {walk}. To leave the game, type 'quit'.\n")
}

/// Whether this player may run this server command; false for anything that
/// is not one, so a server command missing from `server_command_perm` fails
/// closed.
pub fn may_run_server_command(cmd: &Command, client_id: u32, state: &GameState) -> bool {
    server_command_perm(cmd).is_some_and(|p| state.can(client_id, p))
}

/// The permission a server command needs. These signal the server, so the
/// connection layer runs them rather than `execute`, but checks this.
pub fn server_command_perm(cmd: &Command) -> Option<crate::roles::Perm> {
    use crate::roles::Perm;
    match cmd {
        Command::Shutdown      => Some(Perm::Shutdown),
        Command::Reboot        => Some(Perm::Reboot),
        // Sending everyone home and disconnecting them is as drastic as a shutdown.
        Command::RebootRefresh => Some(Perm::Shutdown),
        _                      => None,
    }
}

/// Returns (output_text, keep_playing).
pub fn execute(cmd: Command, client_id: u32, state: &mut GameState) -> (String, bool) {
    let minute = unix_ms_now() / 60_000;
    let act = cmd.acts().then(|| (format!("{cmd:?}"), matches!(cmd, Command::Go(_) | Command::Enter(_) | Command::Blaze(_))));
    let before = state.players.get(&client_id).map(|p| p.core.location);
    let (mut out, prompt) = run(cmd, client_id, state);
    if let Some((key, moving)) = act {
        let moved = state.players.get(&client_id).map(|p| p.core.location) != before;
        match (moving, moved) {
            (true, true)  => state.note_activity(client_id, minute, study::Activity::Moved),
            (true, false) => {}
            (false, _)    => state.note_activity(client_id, minute, study::Activity::Did(key)),
        }
    }
    if let Some(lines) = state.notes.remove(&client_id) {
        out.extend(lines);
    }
    (out, prompt)
}

fn run(cmd: Command, client_id: u32, state: &mut GameState) -> (String, bool) {
    match cmd {
        Command::Look(None)      => (describe_location(client_id, state), true),
        Command::Look(Some(dir)) => (look_direction(dir, client_id, state), true),
        Command::Examine(target) => (cmd_examine(&target, client_id, state), true),
        Command::LookAt(target)  => (cmd_look_at(&target, client_id, state), true),
        Command::Describe(arg)   => (crate::describe::cmd_describe(arg, client_id, state), true),
        Command::Go(dir)         => (go_direction(dir, client_id, state), true),
        Command::Enter(dir)      => (enter_fixture(dir, client_id, state), true),
        Command::Blaze(dir)      => (blaze::cmd_blaze(dir, client_id, state), true),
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
        Command::Help(topic)     => (crate::help::cmd_help(topic.as_deref(), state), true),
        Command::OHelp(query)    => (cmd_ohelp(&query, state), true),
        Command::Time            => (describe_time(state.clock.now()), true),
        Command::Score           => (stats::cmd_score(client_id, state), true),
        Command::Stat { ability, trend } => (stats::cmd_stat(ability, trend, client_id, state), true),
        Command::PointBuy(args)  => (stats::cmd_pointbuy(&args, client_id, state), true),
        Command::Skills(filter)  => (skills::cmd_skills(filter.as_deref(), client_id, state), true),
        Command::Skill { name, trend } => (skills::cmd_skill(&name, trend, client_id, state), true),
        Command::Study(args)     => (study::cmd_study(&args, client_id, state), true),
        Command::Learn(args)     => (learn::cmd_learn(&args, client_id, state), true),
        Command::Search          => (search::cmd_search(client_id, state), true),
        Command::Group(args)     => (group::cmd_group(&args, client_id, state), true),
        Command::Teach(args)     => (teaching::cmd_teach(&args, client_id, state), true),
        Command::Pref { name, value } =>
            (crate::prefs::cmd_pref(name.as_deref(), value.as_deref(), client_id, state), true),
        Command::Prompt(args)    => (prompt::cmd_prompt(&args, client_id, state), true),
        Command::Quit            => ("Farewell.\n".to_string(), false),
        Command::Exit            => (way_out(client_id, state), true),
        Command::Teleport(loc)   => (guarded(state, client_id, crate::roles::Perm::Teleport, |s| teleport(loc, client_id, s)), true),
        Command::GotoPlayer(n)   =>
            (guarded(state, client_id, crate::roles::Perm::Teleport, |s| goto_player(&n, client_id, s)), true),
        Command::Set(args)       => (set::cmd_set(&args, client_id, state), true),
        Command::Role(args)      => (roles::cmd_role(&args, client_id, state), true),
        Command::Players         => (admin::cmd_players(client_id, state), true),
        Command::DeleteChar { name, confirmed } => (admin::cmd_delchar(&name, confirmed, client_id, state), true),
        Command::SetPassword { account, password } =>
            (admin::cmd_set_password(&account, &password, client_id, state), true),
        Command::Password { current, new_password } =>
            (admin::cmd_password(&current, &new_password, client_id, state), true),
        Command::Give(args)      => (admin::cmd_give(&args, client_id, state), true),
        Command::OSearch(args)   => (admin::cmd_osearch(&args, client_id, state), true),
        Command::MobList(args)   => (admin::cmd_moblist(&args, client_id, state), true),
        Command::MobTemplates    => (admin::cmd_mobtemplates(client_id, state), true),
        Command::Kill(target)    => (combat::cmd_kill(&target, client_id, state), true),
        Command::Flee(dir)       => (combat::cmd_flee(dir, client_id, state), true),
        Command::Rest            => (combat::cmd_rest(client_id, state), true),
        Command::Sleep           => (combat::cmd_sleep(client_id, state), true),
        Command::Stand           => (combat::cmd_stand(client_id, state), true),
        Command::Consider(t)     => (combat::cmd_consider(&t, client_id, state), true),
        Command::Scan            => (combat::cmd_scan(client_id, state), true),
        Command::Skin(t)         => (combat::cmd_skin(t.as_deref(), client_id, state), true),
        Command::Balance         => (economy::cmd_balance(client_id, state), true),
        Command::Deposit(a)      => (economy::cmd_deposit(&a, client_id, state), true),
        Command::Withdraw(a)     => (economy::cmd_withdraw(&a, client_id, state), true),
        Command::List            => (economy::cmd_list(client_id, state), true),
        Command::Value(t)        => (economy::cmd_value(&t, client_id, state), true),
        Command::Buy(t)          => (economy::cmd_buy(&t, client_id, state), true),
        Command::Sell(t)         => (economy::cmd_sell(&t, client_id, state), true),
        Command::Calm            => (combat::cmd_calm(client_id, state), true),
        Command::Heal(t)         => (admin::cmd_heal(t.as_deref(), client_id, state), true),
        Command::Inspect(t)      => (admin::cmd_inspect(&t, client_id, state), true),
        Command::EventLog(count) => (admin::event_log(count, client_id, state), true),
        cmd @ (Command::OFind(_) | Command::MobGen(_) | Command::AreaInfo) =>
            (admin::builder_report(cmd, client_id, state), true),
        // These signal the server, so the connection layer handles them.
        Command::Shutdown | Command::Reboot | Command::RebootRefresh =>
            ("(admin command reached execute — this is a bug)\n".to_string(), true),
    }
}

/// A path in the game's data. In tests it is under a temporary folder, so no
/// test can write to the real roles or characters.
fn data_path(path: &str) -> std::path::PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join(format!("rustmud-test-data-{}", std::process::id())).join(path)
    } else {
        path.into()
    }
}

/// Runs `f` only for a player whose roles allow `perm`.
fn guarded(state: &mut GameState, client_id: u32, perm: crate::roles::Perm,
           f: impl FnOnce(&mut GameState) -> String) -> String {
    if state.can(client_id, perm) { f(state) } else { "Permission denied.\n".to_string() }
}

pub(crate) fn location_objects(loc: PlayerLocation, world: &World) -> &[ObjectInstance] {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => world
            .get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
            .map_or(&[], |a| a.objects.as_slice()),
        PlayerLocation::Room { room_id } => world.get_room(room_id).map_or(&[], |r| r.objects.as_slice()),
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None        => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;
    use crate::world::{AreaRef, HexCoord};
    use crate::world::hex::ExitDestination;
    
    
    use crate::world::EvolutionStage;
    use crate::world::object::FixturePermanence;

    #[test]
    fn exit_quits_outdoors_but_shows_the_way_out_inside() {
        let mut state = make_state();
        assert!(matches!(resolve_exit(Command::Exit, CLIENT, &state), Command::Quit));
        state.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        let cmd = resolve_exit(Command::Exit, CLIENT, &state);
        assert!(matches!(cmd, Command::Exit), "not quit indoors");
        let (out, keep_playing) = execute(cmd, CLIENT, &mut state);
        assert_eq!(out, "You are inside a building. The way out is south. To leave the game, type 'quit'.\n");
        assert!(keep_playing);
        assert!(matches!(resolve_exit(Command::Look(None), CLIENT, &state), Command::Look(None)), "others pass through");
    }

    #[test]
    fn drink_consumes_like_eat() {
        let mut state = crate::game::test_support::make_state_with_consumables();
        execute(Command::Drink("stimpak".into()), CLIENT, &mut state);
        assert!(!state.players[&CLIENT].inventory.iter().any(|o| o.template_id == "stimpak"));
    }

    #[test]
    fn ooc_reaches_everyone_else_and_echoes_to_the_speaker() {
        let mut state = make_state();
        state.add_player(2, "bob", "Bob", start_loc());
        state.take_outbox();
        let (out, _) = execute(Command::Ooc("brb {R}".into()), CLIENT, &mut state);
        assert_eq!(out, "{K}[OOC] You: brb {{R}{/}\n");
        assert_eq!(state.take_outbox(), vec![(2, "{K}[OOC] Tester: brb {{R}{/}\n".to_string())]);
    }

    #[test]
    fn ohelp_finds_descriptions_whatever_the_case() {
        let mut state = make_state();
        state.world.object_registry.get_mut("gate").unwrap().description = "A Rusted gate.".into();
        let (out, _) = execute(Command::OHelp(crate::commands::OHelpQuery::Desc("rusted".into())), CLIENT, &mut state);
        assert!(out.contains("gate"), "{out}");
        let (out, _) = execute(Command::OHelp(crate::commands::OHelpQuery::Desc("velvet".into())), CLIENT, &mut state);
        assert!(out.contains("No object descriptions contain"), "{out}");
    }

    #[test]
    fn wmap_shows_the_world_map() {
        let mut state = make_state();
        let (out, keep) = execute(Command::WorldMap, CLIENT, &mut state);
        assert_eq!((out, keep), (state.world.world_map.render(), true));
    }

    #[test]
    fn teleport_and_the_event_log_need_their_permissions() {
        let mut state = make_state();
        let room = PlayerLocation::room(ROOM_ID);
        assert_eq!(execute(Command::Teleport(room), CLIENT, &mut state).0, "Permission denied.\n");
        assert_eq!(execute(Command::EventLog(5), CLIENT, &mut state).0, "Permission denied.\n");
        assert_eq!(state.players[&CLIENT].core.location, start_loc());
        state.players.get_mut(&CLIENT).unwrap().roles = ["builder".to_string()].into();
        assert_eq!(execute(Command::Teleport(room), CLIENT, &mut state).0, "Permission denied.\n", "build is not teleport");
        state.players.get_mut(&CLIENT).unwrap().roles = ["admin".to_string()].into();
        execute(Command::Teleport(room), CLIENT, &mut state);
        assert_eq!(state.players[&CLIENT].core.location, room);
        assert_ne!(execute(Command::EventLog(5), CLIENT, &mut state).0, "Permission denied.\n");
    }

    #[test]
    fn server_commands_need_their_permissions() {
        use crate::roles::Perm;
        let mut state = make_state();
        let allowed = |state: &GameState, cmd: Command| may_run_server_command(&cmd, CLIENT, state);
        assert_eq!(server_command_perm(&Command::Look(None)), None, "ordinary commands need nothing");
        for cmd in [Command::Shutdown, Command::Reboot, Command::RebootRefresh] {
            assert!(!allowed(&state, cmd), "a player without roles");
        }
        state.players.get_mut(&CLIENT).unwrap().roles = ["dev".to_string()].into();
        assert!(allowed(&state, Command::Reboot));
        assert!(!allowed(&state, Command::RebootRefresh), "dev cannot send everyone home");
        assert!(!allowed(&state, Command::Shutdown));
        state.players.get_mut(&CLIENT).unwrap().roles = ["admin".to_string()].into();
        assert!([Command::Shutdown, Command::Reboot, Command::RebootRefresh].into_iter().all(|c| allowed(&state, c)));
        assert!(!allowed(&state, Command::Look(None)), "not a server command, so never allowed by this");
        assert_eq!(server_command_perm(&Command::RebootRefresh), Some(Perm::Shutdown));
    }

    #[test]
    fn a_panic_in_a_command_is_caught_and_reported() {
        let mut state = make_state();
        assert_eq!(caught_reply(CLIENT, &mut state, |_| ("fine\n".into(), false)), ("fine\n".into(), false));
        state.notes.insert(CLIENT, vec!["left over\n".into()]);
        let (out, keep_playing) = caught_reply(CLIENT, &mut state, |_| panic!("deliberate test panic"));
        assert_eq!(out, "Something went wrong and that command did not finish. It has been logged.\n");
        assert!(keep_playing, "the player stays connected");
        assert!(!state.notes.contains_key(&CLIENT), "half-made notes are dropped");
        let (out, _) = execute_caught(Command::Score, CLIENT, &mut state);
        assert!(!out.contains("Something went wrong"), "a normal command is untouched");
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
        let vitals = named(&sent, CLIENT, "Char.Vitals")[0];
        let p = &state.players[&CLIENT];
        let max_sp = p.max_stamina(&state.stats_cfg);
        assert_eq!(vitals["string"], format!("H:{0}/{0} S:{1}/{1}", p.core.max_health, max_sp));
        assert_eq!((vitals["ep"].as_u64(), vitals["maxep"].as_u64()), (Some(u64::from(max_sp)), Some(u64::from(max_sp))));
        assert_eq!(named(&sent, CLIENT, "Char.Status")[0]["con"], 10);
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
            { "name": "Bob",    "channels": ["tell", "gossip", "ooc"] },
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
    fn multiple_clients_independent_locations() {
        let mut state = make_state();
        state.add_player(1, "tester2", "Tester2", start_loc());
        execute(Command::Go(Direction::North), CLIENT, &mut state);
        let expected_north = PlayerLocation::area(HexCoord::new(0, 0), 2);
        assert_eq!(state.players[&CLIENT].core.location, expected_north);
        assert_eq!(state.players[&1].core.location, start_loc());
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
    fn only_creature_types_in_use_are_saved_and_data_ids_win() {
        let mut state = make_state();
        let tmpl = |id: &str, short: &str| -> MonsterTemplate { serde_json::from_value(serde_json::json!({
            "id": id, "names": ["beast"], "short": short, "description": "A beast.", "room_look": "A beast is here.",
            "health_min": 5, "health_max": 5,
            "combat": { "attack": 1, "defense": 1, "damage_min": 1, "damage_max": 2, "xp_value": 1 },
        })).unwrap() };
        for id in ["velk", "orra"] {
            state.generated_mob_templates.insert(id.into(), tmpl(id, "a generated beast"));
        }
        state.monsters.insert(901, MonsterInstance::spawn(901, &tmpl("velk", "a velk"), start_loc()));
        let mut save = WorldSave::default();
        state.capture_world(&mut save);
        assert_eq!(save.generated_mob_templates.keys().collect::<Vec<_>>(), ["velk"], "orra has no living creature");

        let mut state = make_state();
        state.world.mob_registry.insert("velk".into(), tmpl("velk", "a builder's velk"));
        state.restore_generated_mobs(save.generated_mob_templates);
        assert_eq!(state.world.mob_registry["velk"].short, "a builder's velk", "the world data wins");
        assert!(state.generated_mob_templates.is_empty());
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

    #[test]
    fn help_shows_a_topic_through_execute() {
        let mut state = make_state();
        state.help_topics = crate::help::HelpTopics::load(std::path::Path::new("data/world/help.json")).unwrap();
        state.stats_cfg = crate::stats::StatsConfig::load(std::path::Path::new("data/world/stats.json")).unwrap();
        let (out, _) = execute(Command::Help(Some("str".into())), CLIENT, &mut state);
        assert!(out.starts_with("Strength [Topic]\n"), "{out}");
        let (out, _) = execute(Command::Help(Some("look".into())), CLIENT, &mut state);
        assert!(crate::color::colorize(&out, false).starts_with("look ["), "commands keep their help: {out}");
    }
}
