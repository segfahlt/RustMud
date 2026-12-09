//! GMCP: structured data sent beside the text, for client maps, status bars,
//! inventory panes and chat windows. The game keeps, per client, what it last
//! sent; after each event it compares that with the current state and sends
//! only what changed, so every way the state can change is covered without
//! each command having to report it. Message names and shapes follow the Iron
//! Realms reference, the de facto standard that Mudlet and Smudgy read, with the
//! Aardwolf spellings where Smudgy expects them. See design/gmcp.md.
//!
//! The gateway drops any message whose package the client did not ask for, so
//! this module never needs to know what a client supports.

use serde_json::{json, Map, Value};

use crate::clock::{format_game_time, GAME_SECS_PER_DAY};
use crate::color::colorize;
use crate::game::{location_objects, GameState};
use crate::mob::Player;
use crate::world::object::{EquipSlot, ObjectInstance};
use crate::world::PlayerLocation;

/// One line in an item list: IRE's `{ id, name, attrib }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id:     String,
    pub name:   String,
    pub attrib: String,
}

impl Item {
    fn json(&self) -> Value {
        let mut v = json!({ "id": self.id, "name": self.name });
        if !self.attrib.is_empty() {
            v["attrib"] = self.attrib.clone().into();
        }
        v
    }
}

/// What a client was last sent. `None` means "not sent yet", so a fresh view
/// (a new login, or a client that just asked for more packages) gets everything.
#[derive(Debug, Default)]
pub struct View {
    named:    bool,
    channels: bool,
    status:   Option<Map<String, Value>>,
    vitals:   Option<Value>,
    place:    Option<PlayerLocation>,
    info:     Option<Value>,
    players:  Vec<String>,
    inv:      Option<Vec<Item>>,
    room:     Vec<Item>,
    hour:     Option<u64>,
}

/// (client, message, JSON data) ready for the gateway.
pub type Out = Vec<(u32, String, String)>;

fn push(out: &mut Out, client_id: u32, message: &str, data: Value) {
    out.push((client_id, message.to_string(), data.to_string()));
}

pub const CHANNELS: [(&str, &str, &str); 7] = [
    ("say",     "Say",     "say"),
    ("yell",    "Yell",    "yell"),
    ("whisper", "Whisper", "whisper"),
    ("tell",    "Tell",    "tell"),
    ("gossip",  "Gossip",  "gossip"),
    ("ooc",     "OOC",     "ooc"),
    ("faction", "Faction", "faction"),
];

/// Everything due for one client, updating its view.
pub fn update(state: &GameState, client_id: u32, view: &mut View, out: &mut Out) {
    let Some(player) = state.players.get(&client_id) else { return };
    let loc = player.core.location;

    if !view.named {
        push(out, client_id, "Char.Name", json!({ "name": player.core.name, "fullname": player.core.name }));
        push(out, client_id, "Char.StatusVars",
            json!({ "name": "Name", "profession": "Profession", "faction": "Faction",
                    "str": "Strength", "dex": "Dexterity", "con": "Constitution",
                    "int": "Intelligence", "wis": "Wisdom", "cha": "Charisma" }));
        view.named = true;
    }
    if !view.channels {
        let list: Vec<Value> = CHANNELS.iter()
            .map(|(name, caption, command)| json!({ "name": name, "caption": caption, "command": command }))
            .collect();
        push(out, client_id, "Comm.Channel.List", Value::Array(list));
        view.channels = true;
    }

    let status = status(state, player);
    match &view.status {
        None => push(out, client_id, "Char.Status", Value::Object(status.clone())),
        Some(old) => {
            let changed: Map<String, Value> = status.iter()
                .filter(|(k, v)| old.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !changed.is_empty() {
                push(out, client_id, "Char.Status", Value::Object(changed));
            }
        }
    }
    view.status = Some(status);

    let vitals = vitals(state, player);
    if view.vitals.as_ref() != Some(&vitals) {
        push(out, client_id, "Char.Vitals", vitals.clone());
        view.vitals = Some(vitals);
    }

    let hour = state.clock.now() / 3600;
    if view.hour != Some(hour) {
        let message = if view.hour.is_none() { "IRE.Time.List" } else { "IRE.Time.Update" };
        push(out, client_id, message, time(state.clock.now()));
        view.hour = Some(hour);
    }

    let inv = inventory(state, player);
    match &view.inv {
        None      => push(out, client_id, "Char.Items.List", list("inv", &inv)),
        Some(old) => diff_items(out, client_id, "inv", old, &inv, true),
    }
    view.inv = Some(inv);

    let players = players_at(state, client_id, loc);
    let room = room_items(state, loc);
    let info = state.room_info(loc);
    if view.place != Some(loc) {
        if let Some(info) = &info {
            push(out, client_id, "Room.Info", info.clone());
            let status = json!({
                "details": info["name"], "state": format!("In {}", info["zone"].as_str().unwrap_or("the colony")),
                "game": "RustMud",
            });
            push(out, client_id, "External.Discord.Status", status);
        }
        let list: Vec<Value> = players.iter().map(|n| json!({ "name": n, "fullname": n })).collect();
        push(out, client_id, "Room.Players", Value::Array(list));
        push(out, client_id, "Char.Items.List", self::list("room", &room));
        view.place = Some(loc);
    } else {
        // The place itself changed: an area evolved, or an exit opened.
        if let Some(info) = info.as_ref().filter(|i| view.info.as_ref() != Some(*i)) {
            push(out, client_id, "Room.Info", info.clone());
        }
        for gone in view.players.iter().filter(|n| !players.contains(n)) {
            push(out, client_id, "Room.RemovePlayer", json!(gone));
        }
        for came in players.iter().filter(|n| !view.players.contains(n)) {
            push(out, client_id, "Room.AddPlayer", json!({ "name": came, "fullname": came }));
        }
        diff_items(out, client_id, "room", &view.room, &room, false);
    }
    view.info = info;
    view.players = players;
    view.room = room;
}

/// Add, Remove and Update for one location. IRE defines Update for the
/// inventory only, so a changed room item is removed and added again.
fn diff_items(out: &mut Out, client_id: u32, location: &str, old: &[Item], new: &[Item], can_update: bool) {
    for item in old {
        match new.iter().find(|n| n.id == item.id) {
            None => push(out, client_id, "Char.Items.Remove", json!({ "location": location, "item": item.json() })),
            Some(now) if now != item && !can_update => {
                push(out, client_id, "Char.Items.Remove", json!({ "location": location, "item": item.json() }));
                push(out, client_id, "Char.Items.Add", json!({ "location": location, "item": now.json() }));
            }
            Some(now) if now != item => {
                push(out, client_id, "Char.Items.Update", json!({ "location": location, "item": now.json() }));
            }
            Some(_) => {}
        }
    }
    for item in new.iter().filter(|n| !old.iter().any(|o| o.id == n.id)) {
        push(out, client_id, "Char.Items.Add", json!({ "location": location, "item": item.json() }));
    }
}

fn list(location: &str, items: &[Item]) -> Value {
    json!({ "location": location, "items": items.iter().map(Item::json).collect::<Vec<_>>() })
}

fn status(state: &GameState, player: &Player) -> Map<String, Value> {
    let profession = player.profession.as_deref()
        .and_then(|id| state.creation.profession(id))
        .map_or(String::new(), |p| p.name.clone());
    let mut m = Map::new();
    m.insert("name".into(), player.core.name.clone().into());
    m.insert("profession".into(), profession.into());
    m.insert("faction".into(), player.faction.label().into());
    for a in crate::stats::Ability::ALL {
        m.insert(a.short().to_lowercase(), player.stats.abilities.get(a).into());
    }
    m
}

/// Stamina goes in IRE's endurance fields, `ep` and `maxep`, which clients already read.
fn vitals(state: &GameState, player: &Player) -> Value {
    let (hp, max) = (player.core.health, player.core.max_health);
    let (sp, max_sp) = (player.stats.stamina, state.stats_cfg.max_stamina(&player.stats.abilities));
    json!({ "hp": hp, "maxhp": max, "ep": sp, "maxep": max_sp, "string": format!("H:{hp}/{max} S:{sp}/{max_sp}") })
}

/// IRE.Time sends strings. The game has days and hours but no months or years.
fn time(game_secs: u64) -> Value {
    let secs = game_secs % GAME_SECS_PER_DAY;
    json!({
        "day":    (game_secs / GAME_SECS_PER_DAY + 1).to_string(),
        "hour":   (secs / 3600).to_string(),
        "minute": (secs % 3600 / 60).to_string(),
        "string": format_game_time(game_secs),
    })
}

fn item_name(obj: &ObjectInstance, state: &GameState) -> String {
    let short = colorize(obj.short(&state.world.object_registry), false);
    if obj.quantity > 1 { format!("{short} x{}", obj.quantity) } else { short }
}

/// IRE attribute letters: w worn, W wearable, l wielded, c container, t takeable, m monster.
fn attrib(obj: &ObjectInstance, state: &GameState, base: &str) -> String {
    let mut a = base.to_string();
    if let Some(t) = state.world.object_registry.get(&obj.template_id) {
        if base.is_empty() && t.equip_slot.is_some() {
            a.push('W');
        }
        if t.is_container() {
            a.push('c');
        }
    }
    a
}

/// Worn and wielded items first, then what is carried.
pub fn inventory(state: &GameState, player: &Player) -> Vec<Item> {
    let mut items = Vec::new();
    for slot in EquipSlot::all() {
        if let Some(obj) = player.equipment.slot(slot) {
            let base = if matches!(slot, EquipSlot::MainHand | EquipSlot::OffHand) { "l" } else { "w" };
            items.push(Item { id: obj.id.clone(), name: item_name(obj, state), attrib: attrib(obj, state, base) });
        }
    }
    for obj in &player.inventory {
        items.push(Item { id: obj.id.clone(), name: item_name(obj, state), attrib: attrib(obj, state, "") });
    }
    items
}

/// What a player can see in a place: objects that show in the room text, then creatures.
pub fn room_items(state: &GameState, loc: PlayerLocation) -> Vec<Item> {
    let registry = &state.world.object_registry;
    let mut items: Vec<Item> = location_objects(loc, &state.world).iter()
        .filter(|o| !o.visible_line(registry).is_empty())
        .map(|o| {
            let takeable = registry.get(&o.template_id).is_some_and(|t| !t.category.is_fixture());
            let mut a = attrib(o, state, "");
            a.retain(|c| c != 'W');
            if takeable {
                a.insert(0, 't');
            }
            Item { id: o.id.clone(), name: item_name(o, state), attrib: a }
        })
        .collect();
    items.extend(crate::npcs::here(state, loc).map(|t| Item {
        id: format!("npc-{}", t.id), name: colorize(&t.short, false), attrib: "m".into(),
    }));
    let mut mobs: Vec<Item> = state.monsters.values()
        .filter(|m| !m.dead && m.core.location == loc)
        .filter_map(|m| state.world.mob_registry.get(&m.template_id).map(|t| (m, t)))
        .map(|(m, t)| Item { id: format!("mob-{}", m.id), name: colorize(&t.short, false), attrib: "m".into() })
        .collect();
    mobs.sort_by(|a, b| a.id.cmp(&b.id));
    items.extend(mobs);
    items
}

fn players_at(state: &GameState, client_id: u32, loc: PlayerLocation) -> Vec<String> {
    let mut names: Vec<String> = state.players.iter()
        .filter(|(id, p)| **id != client_id && p.core.location == loc)
        .map(|(_, p)| p.core.name.clone())
        .collect();
    names.sort();
    names
}

/// Answers a client's request. Unknown requests are ignored, as GMCP expects.
pub fn request(state: &GameState, client_id: u32, message: &str, data: &str, view: &mut View, out: &mut Out) {
    let Some(player) = state.players.get(&client_id) else { return };
    match message.to_ascii_lowercase().as_str() {
        "char.items.inv" => {
            let inv = inventory(state, player);
            push(out, client_id, "Char.Items.List", list("inv", &inv));
            view.inv = Some(inv);
        }
        "char.items.room" => {
            let room = room_items(state, player.core.location);
            push(out, client_id, "Char.Items.List", list("room", &room));
            view.room = room;
        }
        "char.items.contents" => {
            let id = serde_json::from_str::<Value>(data).ok()
                .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                .unwrap_or_else(|| data.trim().to_string());
            if let Some(items) = contents(state, player, &id) {
                push(out, client_id, "Char.Items.List", list(&format!("rep{id}"), &items));
            }
        }
        // Only channels the asker shares with each player, so a rival's
        // faction is never revealed. Say, yell and whisper depend on place.
        "comm.channel.players" => {
            let mut others: Vec<&Player> = state.players.values().collect();
            others.sort_by(|a, b| a.core.name.cmp(&b.core.name));
            let list: Vec<Value> = others.iter()
                .map(|p| {
                    let mut channels = vec!["tell", "gossip", "ooc"];
                    if p.faction == player.faction {
                        channels.push("faction");
                    }
                    json!({ "name": p.core.name, "channels": channels })
                })
                .collect();
            push(out, client_id, "Comm.Channel.Players", Value::Array(list));
        }
        "ire.time.request" => push(out, client_id, "IRE.Time.List", time(state.clock.now())),
        "external.discord.hello" => push(out, client_id, "External.Discord.Info", json!({})),
        "external.discord.get" => {
            if let Some(info) = state.room_info(player.core.location) {
                let status = json!({
                    "details": info["name"], "state": format!("In {}", info["zone"].as_str().unwrap_or("the colony")),
                    "game": "RustMud",
                });
                push(out, client_id, "External.Discord.Status", status);
            }
        }
        "char.skills.get" => skills_request(state, player, data, client_id, out),
        _ => {}
    }
}

/// IRE's three answers to `Char.Skills.Get`: the groups with no group named,
/// a group's skills with one, and one skill's details with a group and name.
fn skills_request(state: &GameState, player: &Player, data: &str, client_id: u32, out: &mut Out) {
    let cfg = &state.skills_cfg;
    let asked: Value = serde_json::from_str(data).unwrap_or(Value::Null);
    let field = |key: &str| asked.get(key).and_then(Value::as_str).map(str::to_lowercase);
    let best_rank = |group: &str| {
        let best = cfg.skills.iter().filter(|s| s.group == group).map(|s| player.skills.value(&s.id)).max();
        cfg.rank(best.unwrap_or_default()).to_string()
    };
    let Some(wanted) = field("group") else {
        let groups: Vec<Value> = cfg.groups.iter()
            .map(|g| json!({ "name": g.name, "rank": best_rank(&g.id) }))
            .collect();
        push(out, client_id, "Char.Skills.Groups", Value::Array(groups));
        return;
    };
    let Some(group) = cfg.groups.iter().find(|g| g.id == wanted || g.name.to_lowercase() == wanted) else { return };
    let mut skills: Vec<&crate::skills::SkillDef> = cfg.skills.iter().filter(|s| s.group == group.id).collect();
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    match field("name") {
        None => {
            let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
            let descs: Vec<&str> = skills.iter().map(|s| s.description.as_str()).collect();
            push(out, client_id, "Char.Skills.List", json!({ "group": group.name, "list": names, "descs": descs }));
        }
        Some(name) => {
            let Some(s) = skills.iter().find(|s| s.name.to_lowercase() == name || s.id == name) else { return };
            let value = player.skills.value(&s.id);
            let info = format!("{}: {value} ({}). {}.", s.name, cfg.rank(value), s.description);
            push(out, client_id, "Char.Skills.Info", json!({ "group": group.name, "skill": s.name, "info": info }));
        }
    }
}

/// The contents of a container the player could look into, by the same rules
/// as `look in`: one they carry or wear, or the locker here, which opens onto
/// their own things. A container on the floor must be picked up first, and a
/// closed one shows nothing.
fn contents(state: &GameState, player: &Player, id: &str) -> Option<Vec<Item>> {
    let registry = &state.world.object_registry;
    let worn = EquipSlot::all().into_iter().filter_map(|s| player.equipment.slot(s).as_ref());
    let carried = player.inventory.iter().chain(worn);
    let lockers = location_objects(player.core.location, &state.world).iter()
        .filter(|o| registry.get(&o.template_id).is_some_and(|t| t.is_personal()));
    let obj = carried.chain(lockers).find(|o| o.id == id)?;
    let tmpl = registry.get(&obj.template_id)?;
    if !tmpl.is_container() {
        return None;
    }
    let held: &[ObjectInstance] = if tmpl.is_personal() {
        if tmpl.is_closeable() && !player.locker_open { return None; }
        &player.locker
    } else {
        if tmpl.is_closeable() && obj.state.as_deref() != Some("open") { return None; }
        &obj.contents
    };
    Some(held.iter().map(|o| Item { id: o.id.clone(), name: item_name(o, state), attrib: attrib(o, state, "") }).collect())
}

/// A chat line for the listener's chat window, in both spellings in use:
/// IRE's `Comm.Channel.Text` (Mudlet) and Aardwolf's `Comm.Channel` (Smudgy).
pub fn chat(out: &mut Out, to: u32, channel: &str, talker: &str, line: &str) {
    let text = colorize(line, false).trim_end().to_string();
    push(out, to, "Comm.Channel.Text", json!({ "channel": channel, "talker": talker, "text": text }));
    push(out, to, "Comm.Channel", json!({ "chan": channel, "player": talker, "msg": text }));
}
