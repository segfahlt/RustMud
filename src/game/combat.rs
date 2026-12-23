//! Phase 1 combat loop: classic 2-second auto-attack rounds (`PULSE_VIOLENCE`),
//! `kill`, `flee`, `consider`, unified 6-stat modifiers, pack help
//! (`calls_for_help` or `INT >= 5`), mob memory/grudges, smart aggro
//! (`INT >= 10` uses `consider`), skill training, mob fleeing, and loot drops.
//! See `design/combat.md`.

use rand::Rng;

use super::*;
use crate::mob::MonsterInstance;
use crate::stats::Ability;
use crate::world::{Direction, LifeStage, MobStats, MonsterTemplate, ObjectInstance, PlayerLocation};

/// Classic DikuMUD / CircleMUD `PULSE_VIOLENCE` interval.
pub const COMBAT_PULSE_SECS: u64 = 2;

/// Returns whether anyone (player or mob) is currently engaged in combat.
pub fn any_fighting(state: &GameState) -> bool {
    state.players.values().any(|p| p.combat_target.is_some())
        || state.monsters.values().any(|m| !m.dead && m.combat_target.is_some())
}

/// Shared threat rating from the **player's** perspective: positive means the
/// player has the advantage, negative means the mob does. Used by both
/// `consider <target>` and smart mobs (`INT >= 10`).
pub fn consider_score(p: &Player, m: &MonsterInstance, tmpl: &MonsterTemplate, state: &GameState) -> i32 {
    let p_str = crate::stats::modifier(p.stats.abilities.get(Ability::Str));
    let p_dex = crate::stats::modifier(p.stats.abilities.get(Ability::Dex));
    let p_hp = p.core.health as i32;
    let p_skill = (weapon_skill_value(p, &state.world.object_registry) / 10.0).round() as i32;
    let p_power = p_hp + (p_str + p_dex) * 4 + p_skill;

    let m_str = MobStats::modifier(m.stats.str);
    let m_dex = MobStats::modifier(m.stats.dex);
    let (w_bonus, _) = mob_weapon_bonus(m, &state.world.object_registry);
    let m_power = m.core.health as i32 + (m_str + m_dex) * 4 + tmpl.combat.attack as i32 + tmpl.combat.defense as i32 + (w_bonus as i32) * 3;
    p_power - m_power
}

/// Whether an object can be picked up and wielded by an `INT >= 10` creature.
fn is_mob_weapon(t: &crate::world::ObjectTemplate) -> bool {
    !t.is_quest()
        && !t.flags.contains(&crate::world::object::ObjectFlag::Bonded)
        && (matches!(t.category, crate::world::object::ObjectCategory::Weapon)
            || t.flags.contains(&crate::world::object::ObjectFlag::ClearingTool))
}

/// Damage bonus and display name for a creature's wielded main-hand item.
fn mob_weapon_bonus(m: &MonsterInstance, registry: &ObjectRegistry) -> (u32, Option<String>) {
    let Some(w) = m.equipment.main_hand.as_ref() else { return (0, None) };
    let Some(t) = registry.get(&w.template_id) else { return (1, None) };
    let bonus = match t.weight {
        Weight::Heavy  => 4,
        Weight::Medium => 3,
        Weight::Light  => 2,
        _              => 1,
    };
    (bonus, Some(t.short.clone()))
}

/// Gives a newly spawned `INT >= 10` creature a chance to carry a scavenged
/// weapon or clearing tool (lost settler gear in the bush).
pub fn arm_if_smart(inst: &mut MonsterInstance, registry: &ObjectRegistry, rng: &mut impl Rng) {
    if inst.stats.int < 10 || inst.equipment.main_hand.is_some() {
        return;
    }
    let chance = if inst.stats.int >= 15 { 65 } else { 35 };
    if rng.gen_range(0..100) >= chance {
        return;
    }
    let mut pool: Vec<&str> = registry.values()
        .filter(|t| is_mob_weapon(t))
        .map(|t| t.id.as_str())
        .collect();
    if pool.is_empty() {
        return;
    }
    pool.sort_unstable();
    let tid = pool[rng.gen_range(0..pool.len())];
    inst.equipment.main_hand = Some(ObjectInstance::new(tid));
}

/// Lets an unarmed `INT >= 10` creature pick up and wield a visible weapon or
/// tool from the floor. (When corpses land in Phase 3, check corpse contents too.)
fn maybe_scavenge_weapon(mob_id: u32, loc: PlayerLocation, state: &mut GameState) -> Option<String> {
    let (smart, unarmed) = {
        let m = state.monsters.get(&mob_id)?;
        (m.stats.int >= 10, m.equipment.main_hand.is_none())
    };
    if !smart || !unarmed {
        return None;
    }
    let idx = location_objects(loc, &state.world).iter().position(|o| {
        state.world.object_registry.get(&o.template_id)
            .is_some_and(|t| !t.is_hidden() && is_mob_weapon(t))
    })?;
    let taken = match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            state.world.get_zone_mut(HexCoord::new(zone_q, zone_r))?
                .get_area_mut(area_id)?
                .objects.remove(idx)
        }
        PlayerLocation::Room { room_id } => {
            state.world.rooms.get_mut(&room_id)?.objects.remove(idx)
        }
    };
    state.forget_found(&taken.id);
    let wname = state.world.object_registry.get(&taken.template_id)
        .map_or_else(|| taken.template_id.clone(), |t| t.short.clone());
    if let Some(m) = state.monsters.get_mut(&mob_id) {
        m.equipment.main_hand = Some(taken);
    }
    Some(wname)
}

fn consider_label(score: i32) -> &'static str {
    match score {
        30..     => "{G}an easy match{/}",
        12..=29  => "{g}a fair fight in your favour{/}",
        -11..=11 => "{Y}evenly matched{/}",
        -29..=-12 => "{y}a dangerous fight{/}",
        _        => "{R}likely fatal{/}",
    }
}

fn weapon_skill_id(p: &Player, registry: &ObjectRegistry) -> &'static str {
    let Some(w) = p.equipment.main_hand.as_ref() else { return "unarmed" };
    let Some(t) = registry.get(&w.template_id) else { return "melee" };
    let id = t.id.as_str();
    if id.contains("pistol") || id.contains("rifle") || id.contains("gun") {
        "firearms"
    } else if id.contains("bow") || id.contains("sling") {
        "bows_thrown"
    } else {
        "melee"
    }
}

fn weapon_skill_value(p: &Player, registry: &ObjectRegistry) -> f64 {
    p.skills.value(weapon_skill_id(p, registry)).points()
}

fn find_mob_here(loc: PlayerLocation, target: &str, state: &GameState) -> Option<u32> {
    let mut matches: Vec<(u32, bool)> = state.monsters.values()
        .filter(|m| !m.dead && m.core.location == loc)
        .filter_map(|m| {
            let tmpl = state.world.mob_registry.get(&m.template_id)?;
            if tmpl.matches_name(target) || m.core.name.to_lowercase().contains(target) {
                Some((m.id, m.stage == LifeStage::Adult))
            } else {
                None
            }
        })
        .collect();
    matches.sort_by_key(|&(id, _)| id);
    matches.first().map(|&(id, _)| id)
}

fn player_damage_range(p: &Player, registry: &ObjectRegistry) -> (u32, u32) {
    let Some(w) = p.equipment.main_hand.as_ref() else { return (1, 4) };
    let Some(t) = registry.get(&w.template_id) else { return (2, 5) };
    match t.weight {
        Weight::Heavy  => (4, 10),
        Weight::Medium => (3, 7),
        Weight::Light  => (2, 5),
        _              => (1, 4),
    }
}

pub(super) fn cmd_consider(target: &str, client_id: u32, state: &GameState) -> String {
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let Some(mob_id) = find_mob_here(p.core.location, target, state) else {
        return format!("There is no '{target}' here.\n");
    };
    let m = &state.monsters[&mob_id];
    let Some(tmpl) = state.world.mob_registry.get(&m.template_id) else { return String::new() };
    let score = consider_score(p, m, tmpl, state);
    let mut out = format!("{} looks like {}.\n", capitalize(&m.core.name), consider_label(score));
    if m.stats.int >= 15 {
        out.push_str("{M}Its gaze is unnervingly sharp — there is real thought behind it.{/}\n");
    } else if m.stats.int >= 10 {
        out.push_str("{m}It watches you warily, sizing you up.{/}\n");
    }
    if m.stats.coherence >= 60 {
        out.push_str("{C}A faint coherence hum lingers around it.{/}\n");
    }
    if let (_, Some(wname)) = mob_weapon_bonus(m, &state.world.object_registry) {
        out.push_str(&format!("{{y}}It is wielding {wname}.{{/}}\n"));
    }
    out
}

pub(super) fn cmd_kill(target: &str, client_id: u32, state: &mut GameState) -> String {
    let Some((loc, char_id, p_name)) = state.players.get(&client_id)
        .map(|p| (p.core.location, p.character_id.clone(), p.core.name.clone()))
    else {
        return String::new();
    };
    let Some(mob_id) = find_mob_here(loc, target, state) else {
        return format!("There is no '{target}' here.\n");
    };
    let mob_name = state.monsters[&mob_id].core.name.clone();
    let tid = state.monsters[&mob_id].template_id.clone();
    let (calls_for_help, mob_int) = (
        state.world.mob_registry.get(&tid).is_some_and(|t| t.calls_for_help),
        state.monsters[&mob_id].stats.int,
    );

    if let Some(p) = state.players.get_mut(&client_id) {
        p.posture = crate::mob::player::Posture::Standing;
        p.combat_target = Some(mob_id);
    }
    if let Some(m) = state.monsters.get_mut(&mob_id) {
        if m.combat_target.is_none() {
            m.combat_target = Some(client_id);
        }
        m.remember_attacker(&char_id);
    }

    let mut out = format!("{{y}}You attack {mob_name}!{{/}}\n");
    tell_others(state, loc, client_id, &format!("{p_name} attacks {mob_name}!\n"));

    // Pack help: `calls_for_help` or `INT >= 5` calls same-species adults here.
    if calls_for_help || mob_int >= 5 {
        let allies: Vec<u32> = state.monsters.values()
            .filter(|m| !m.dead && m.id != mob_id && m.template_id == tid
                && m.core.location == loc && m.stage == LifeStage::Adult && m.combat_target.is_none())
            .map(|m| m.id)
            .collect();
        for ally_id in allies {
            if let Some(ally) = state.monsters.get_mut(&ally_id) {
                ally.combat_target = Some(client_id);
                ally.remember_attacker(&char_id);
                out.push_str(&format!("{{Y}}{} rushes in to defend its kind!{{/}}\n", capitalize(&ally.core.name)));
            }
        }
    }
    out
}

/// Returns the lowest-id living mob at `loc` currently attacking `client_id`.
fn next_attacker_here(client_id: u32, loc: PlayerLocation, state: &GameState) -> Option<u32> {
    let mut ids: Vec<u32> = state.monsters.values()
        .filter(|m| !m.dead && m.core.location == loc && m.combat_target == Some(client_id))
        .map(|m| m.id)
        .collect();
    ids.sort_unstable();
    ids.into_iter().next()
}

/// Stamina spent per `flee` attempt (whether or not in combat).
pub const FLEE_STAMINA_COST: u32 = 5;

pub(super) fn cmd_flee(dir_arg: Option<Direction>, client_id: u32, state: &mut GameState) -> String {
    let Some((loc, char_id, p_name, target_id, p_dex, p_tactics, stamina)) = state.players.get(&client_id).map(|p| (
        p.core.location,
        p.character_id.clone(),
        p.core.name.clone(),
        p.combat_target,
        crate::stats::modifier(p.stats.abilities.get(Ability::Dex)),
        p.skills.value("tactics").points() as i32,
        p.stats.stamina,
    )) else {
        return String::new();
    };
    if stamina < FLEE_STAMINA_COST {
        return "{y}You are too exhausted to flee!{/}\n".to_string();
    }
    let mob_id = target_id.or_else(|| next_attacker_here(client_id, loc, state));
    if let Some(p) = state.players.get_mut(&client_id) {
        p.posture = crate::mob::player::Posture::Standing;
        p.stats.stamina = p.stats.stamina.saturating_sub(FLEE_STAMINA_COST);
    }
    let mut rng = rand::thread_rng();
    if let Some(mid) = mob_id {
        let mob_dex = state.monsters.get(&mid).map_or(0, |m| MobStats::modifier(m.stats.dex));
        let chance = (60 + (p_dex - mob_dex) * 8 + p_tactics / 2).clamp(20, 95);
        if rng.gen_range(0..100) >= chance {
            return "{y}You try to flee, but fail to break away!{{/}\n".to_string();
        }
    }

    let escape = pick_escape_exit(loc, dir_arg, state, &mut rng);
    if let Some(p) = state.players.get_mut(&client_id) {
        p.combat_target = None;
    }
    for m in state.monsters.values_mut().filter(|m| m.combat_target == Some(client_id)) {
        m.combat_target = None;
        m.remember_attacker(&char_id);
    }
    if let Some((dir, new_loc)) = escape {
        if let Some(p) = state.players.get_mut(&client_id) {
            p.core.location = new_loc;
        }
        let msg = if mob_id.is_some() {
            tell_others(state, loc, client_id, &format!("{p_name} flees {dir}!\n"));
            format!("{{G}}You break away and flee {dir}!{{/}}\n\n{}", describe_location(client_id, state))
        } else {
            tell_others(state, loc, client_id, &format!("{p_name} bolts {dir}!\n"));
            format!("{{G}}You bolt {dir}!{{/}}\n\n{}", describe_location(client_id, state))
        };
        msg
    } else if mob_id.is_some() {
        "{G}You break away from the fight!{{/}\n".to_string()
    } else {
        "There is nowhere to flee!\n".to_string()
    }
}

/// All exits leading away from `loc`, paired with their destinations.
fn adjacent_exits(loc: PlayerLocation, state: &GameState) -> Vec<(Direction, PlayerLocation)> {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            let area_ref = AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id };
            area_exits(&state.world, area_ref)
        }
        PlayerLocation::Room { room_id } => state.world.get_room(room_id)
            .map(|room| {
                room.exits.iter()
                    .map(|(&d, dest)| {
                        let to = match dest {
                            ExitDestination::Room { room_id } => PlayerLocation::room(*room_id),
                            ExitDestination::Fixture(f) => PlayerLocation::area(f.zone, f.area_id),
                        };
                        (d, to)
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Sit down and rest for faster HP, stamina and Composure recovery.
pub(super) fn cmd_rest(client_id: u32, state: &mut GameState) -> String {
    use crate::mob::player::Posture;
    let Some((loc, fighting, posture, name)) = state.players.get(&client_id)
        .map(|p| (p.core.location, p.combat_target.is_some(), p.posture, p.core.name.clone()))
    else {
        return String::new();
    };
    if fighting || next_attacker_here(client_id, loc, state).is_some() {
        return "You can't rest while you're fighting!\n".to_string();
    }
    if posture == Posture::Resting {
        return "You are already resting.\n".to_string();
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.posture = Posture::Resting;
    }
    tell_others(state, loc, client_id, &format!("{name} sits down to rest.\n"));
    "{g}You sit down and rest. You'll recover HP, stamina and Composure faster.{/}\n".to_string()
}

/// Lie down and sleep for the fastest HP, stamina and Composure recovery.
pub(super) fn cmd_sleep(client_id: u32, state: &mut GameState) -> String {
    use crate::mob::player::Posture;
    let Some((loc, fighting, posture, name)) = state.players.get(&client_id)
        .map(|p| (p.core.location, p.combat_target.is_some(), p.posture, p.core.name.clone()))
    else {
        return String::new();
    };
    if fighting || next_attacker_here(client_id, loc, state).is_some() {
        return "You can't sleep while you're fighting!\n".to_string();
    }
    if posture == Posture::Sleeping {
        return "You are already asleep.\n".to_string();
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.posture = Posture::Sleeping;
    }
    tell_others(state, loc, client_id, &format!("{name} lies down to sleep.\n"));
    "{c}You lie down and drift off to sleep. You'll recover quickly here.{/}\n".to_string()
}

/// Stand up from resting or wake from sleep.
pub(super) fn cmd_stand(client_id: u32, state: &mut GameState) -> String {
    use crate::mob::player::Posture;
    let Some((loc, posture, name)) = state.players.get(&client_id)
        .map(|p| (p.core.location, p.posture, p.core.name.clone()))
    else {
        return String::new();
    };
    if posture == Posture::Standing {
        return "You are already on your feet.\n".to_string();
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.posture = Posture::Standing;
    }
    let (self_msg, other_msg) = if posture == Posture::Sleeping {
        ("You wake and get to your feet.\n", format!("{name} wakes and stands up.\n"))
    } else {
        ("You stand up.\n", format!("{name} stands up.\n"))
    };
    tell_others(state, loc, client_id, &other_msg);
    self_msg.to_string()
}

/// Staff command (`Perm::Build`): ceases all fighting in the caller's location
/// and clears grudges on creatures here so they don't immediately re-aggro.
pub fn cmd_calm(client_id: u32, state: &mut GameState) -> String {
    if !state.can(client_id, crate::roles::Perm::Build) {
        return "Permission denied.\n".to_string();
    }
    let Some((loc, who)) = state.players.get(&client_id)
        .map(|p| (p.core.location, p.core.name.clone()))
    else {
        return String::new();
    };
    let mut calmed_players = 0usize;
    let mut calmed_mobs = 0usize;
    for p in state.players.values_mut().filter(|p| p.core.location == loc) {
        if p.combat_target.take().is_some() {
            calmed_players += 1;
        }
    }
    for m in state.monsters.values_mut().filter(|m| !m.dead && m.core.location == loc) {
        let was_busy = m.combat_target.take().is_some() || !m.memory.is_empty();
        m.memory.clear();
        if was_busy {
            calmed_mobs += 1;
        }
    }
    if calmed_players == 0 && calmed_mobs == 0 {
        return "Everyone here is already calm.\n".to_string();
    }
    tell_others(state, loc, client_id, &format!("{{c}}{who} calms the room — all fighting stops.{{/}}\n"));
    format!("{{c}}All fighting stops ({calmed_players} player(s), {calmed_mobs} creature(s) calmed).{{/}}\n")
}

/// Shows living creatures in adjacent areas/rooms, name only.
pub fn cmd_scan(client_id: u32, state: &GameState) -> String {
    let Some(loc) = state.players.get(&client_id).map(|p| p.core.location) else {
        return String::new();
    };
    let mut exits = adjacent_exits(loc, state);
    exits.sort_by_key(|(d, _)| d.to_string());

    let mut lines = Vec::new();
    for (dir, dest) in exits {
        let mut names: Vec<&str> = state.monsters.values()
            .filter(|m| !m.dead && m.core.location == dest)
            .map(|m| m.core.name.as_str())
            .collect();
        if !names.is_empty() {
            names.sort_unstable();
            lines.push(format!("  {{y}}{dir:<10}{{/}} {}", names.join(", ")));
        }
    }
    if lines.is_empty() {
        return "You scan your surroundings, but see no creatures nearby.\n".to_string();
    }
    format!("{{c}}You scan your surroundings:{{/}}\n{}\n", lines.join("\n"))
}

fn pick_escape_exit(loc: PlayerLocation, dir_arg: Option<Direction>, state: &GameState, rng: &mut impl Rng) -> Option<(Direction, PlayerLocation)> {
    let exits = adjacent_exits(loc, state);
    if let Some(d) = dir_arg {
        return exits.into_iter().find(|(dir, _)| *dir == d);
    }
    if exits.is_empty() { None } else { Some(exits[rng.gen_range(0..exits.len())]) }
}

fn tell_others(state: &mut GameState, loc: PlayerLocation, skip: u32, text: &str) {
    let ids: Vec<u32> = state.players.iter()
        .filter(|(id, p)| **id != skip && p.core.location == loc)
        .map(|(&id, _)| id)
        .collect();
    for id in ids {
        state.push_outbox(id, text.to_string());
    }
}

/// Checks whether any aggressive or grudging mobs in the player's new area
/// attack on sight (`INT >= 10` runs `consider` first).
pub fn check_aggro(client_id: u32, state: &mut GameState) {
    let Some((loc, char_id)) = state.players.get(&client_id)
        .map(|p| (p.core.location, p.character_id.clone()))
    else {
        return;
    };
    if !matches!(loc, PlayerLocation::Area { .. }) {
        return;
    }
    let candidates: Vec<u32> = state.monsters.values()
        .filter(|m| !m.dead && m.core.location == loc && m.combat_target.is_none())
        .map(|m| m.id)
        .collect();
    for mob_id in candidates {
        if let Some(wname) = maybe_scavenge_weapon(mob_id, loc, state) {
            let mob_name = state.monsters[&mob_id].core.name.clone();
            state.push_outbox(client_id, format!(
                "{{y}}{} snatches up {wname} and wields it!{{/}}\n", capitalize(&mob_name)
            ));
        }
        let engage = {
            let p = &state.players[&client_id];
            let m = &state.monsters[&mob_id];
            let Some(tmpl) = state.world.mob_registry.get(&m.template_id) else { continue };
            let wants = m.remembers(&char_id) || tmpl.aggressive;
            let hp_pct = if m.core.max_health > 0 { (m.core.health * 100) / m.core.max_health } else { 0 };
            let badly_hurt = tmpl.flee_threshold > 0 && hp_pct <= u32::from(tmpl.flee_threshold);
            if !wants || badly_hurt {
                false
            } else if m.stats.int >= 10 {
                // Smart mobs consider their odds; only attack if they don't look outmatched.
                consider_score(p, m, tmpl, state) <= 12
            } else {
                true
            }
        };
        if engage {
            let mob_name = state.monsters[&mob_id].core.name.clone();
            if let Some(m) = state.monsters.get_mut(&mob_id) {
                m.combat_target = Some(client_id);
            }
            if let Some(p) = state.players.get_mut(&client_id) && p.combat_target.is_none() {
                p.combat_target = Some(mob_id);
            }
            state.push_outbox(client_id, format!("{{R}}{} lunges at you!{{/}}\n", capitalize(&mob_name)));
        }
    }
}

/// Runs one `PULSE_VIOLENCE` round (2 seconds) for every active combatant.
pub fn tick_combat(state: &mut GameState) {
    let mut rng = rand::thread_rng();
    tick_combat_with_rng(state, &mut rng);
}

pub(super) fn tick_combat_with_rng(state: &mut GameState, rng: &mut impl Rng) {
    // 1. Players swing at their targets.
    let p_ids: Vec<u32> = state.players.keys().copied().collect();
    for cid in p_ids {
        let Some((target_id, loc, p_str, p_dex, p_skill_id, p_skill_val, dmg_min, dmg_max, p_name)) =
            state.players.get(&cid).and_then(|p| {
                let tid = p.combat_target?;
                let sid = weapon_skill_id(p, &state.world.object_registry);
                let (dmin, dmax) = player_damage_range(p, &state.world.object_registry);
                Some((
                    tid,
                    p.core.location,
                    crate::stats::modifier(p.stats.abilities.get(Ability::Str)),
                    crate::stats::modifier(p.stats.abilities.get(Ability::Dex)),
                    sid,
                    p.skills.value(sid).points(),
                    dmin,
                    dmax,
                    p.core.name.clone(),
                ))
            })
        else {
            continue;
        };
        let Some((mob_loc, mob_name, mob_dex, mob_def, mob_tid)) = state.monsters.get(&target_id)
            .filter(|m| !m.dead)
            .and_then(|m| {
                let t = state.world.mob_registry.get(&m.template_id)?;
                Some((m.core.location, m.core.name.clone(), MobStats::modifier(m.stats.dex), t.combat.defense, m.template_id.clone()))
            })
        else {
            if let Some(p) = state.players.get_mut(&cid) { p.combat_target = None; }
            continue;
        };
        if mob_loc != loc {
            if let Some(p) = state.players.get_mut(&cid) { p.combat_target = None; }
            continue;
        }
        let hit_chance = (65 + (p_dex - mob_dex) * 5 + (p_skill_val as i32) - (mob_def as i32) * 2).clamp(15, 95);
        if rng.gen_range(0..100) < hit_chance {
            let base = rng.gen_range(dmg_min..=dmg_max) as i32;
            let dmg = (base + p_str).max(1) as u32;
            let dead = if let Some(m) = state.monsters.get_mut(&target_id) {
                m.core.health = m.core.health.saturating_sub(dmg);
                m.core.health == 0
            } else {
                false
            };
            state.push_outbox(cid, format!("{{G}}You strike {mob_name} for {dmg} damage.{{/}}\n"));
            for line in state.practise(cid, p_skill_id, (mob_def as f64) * 4.0) {
                state.push_outbox(cid, format!("{line}\n"));
            }
            for line in state.practise(cid, "tactics", 15.0) {
                state.push_outbox(cid, format!("{line}\n"));
            }
            if dead {
                kill_mob(target_id, &mob_tid, &mob_name, loc, cid, &p_name, state, rng);
            }
        } else {
            state.push_outbox(cid, format!("You swing at {mob_name} and miss.\n"));
        }
    }

    // 2. Living mobs swing back (or flee if below `flee_threshold`).
    let m_ids: Vec<u32> = state.monsters.keys().copied().collect();
    for mid in m_ids {
        let Some((cid, loc, mob_name, mob_str, mob_dex, hp, max_hp, tmpl)) = state.monsters.get(&mid)
            .filter(|m| !m.dead && m.combat_target.is_some())
            .and_then(|m| {
                let t = state.world.mob_registry.get(&m.template_id)?.clone();
                Some((
                    m.combat_target?, m.core.location, m.core.name.clone(),
                    MobStats::modifier(m.stats.str), MobStats::modifier(m.stats.dex),
                    m.core.health, m.core.max_health, t,
                ))
            })
        else {
            continue;
        };
        let Some(p_loc) = state.players.get(&cid).map(|p| p.core.location) else {
            if let Some(m) = state.monsters.get_mut(&mid) { m.combat_target = None; }
            continue;
        };
        if p_loc != loc {
            if let Some(m) = state.monsters.get_mut(&mid) { m.combat_target = None; }
            continue;
        }
        // If a mob is hitting an idle player, auto-target it so they always fight back.
        let mut wake_msg = None;
        if let Some(p) = state.players.get_mut(&cid) {
            if p.posture != crate::mob::player::Posture::Standing {
                wake_msg = Some(if p.posture == crate::mob::player::Posture::Sleeping {
                    "{y}You jolt awake!{/}\n"
                } else {
                    "{y}You scramble to your feet!{/}\n"
                });
                p.posture = crate::mob::player::Posture::Standing;
            }
            if p.combat_target.is_none() {
                p.combat_target = Some(mid);
            }
        }
        if let Some(wake) = wake_msg {
            state.push_outbox(cid, wake.to_string());
        }
        // Mob flee check
        let hp_pct = if max_hp > 0 { (hp * 100) / max_hp } else { 0 };
        if tmpl.flee_threshold > 0 && hp_pct <= u32::from(tmpl.flee_threshold)
            && let Some((dir, escape)) = pick_escape_exit(loc, None, state, rng)
        {
            if let Some(m) = state.monsters.get_mut(&mid) {
                m.core.location = escape;
                m.combat_target = None;
            }
            if let Some(p) = state.players.get_mut(&cid) && p.combat_target == Some(mid) {
                p.combat_target = None;
            }
            state.push_outbox(cid, format!("{{y}}{} bolts {dir} and flees!{{/}}\n", capitalize(&mob_name)));
            tell_others(state, loc, cid, &format!("{} bolts {dir} and flees!\n", capitalize(&mob_name)));
            tell_others(state, escape, cid, &format!("{} rushes in, fleeing!\n", capitalize(&mob_name)));
            continue;
        }
        // Smart mob weapon scavenging: pick up a visible weapon/tool on the floor.
        if let Some(wname) = maybe_scavenge_weapon(mid, loc, state) {
            state.push_outbox(cid, format!(
                "{{y}}{} snatches up {wname} and wields it!{{/}}\n", capitalize(&mob_name)
            ));
        }
        // Coherence ability: Field Mend (high-coherence zones/creatures regenerate a little HP).
        if let Some(healed) = maybe_field_mend(mid, state, rng) {
            state.push_outbox(cid, format!(
                "{{C}}{} draws on the coherence field, mending {healed} HP.{{/}}\n",
                capitalize(&mob_name)
            ));
        }
        // Coherence ability: Resonance Pulse substitutes a physical swing (~25% at coh >= 60).
        if (tmpl.combat.attack_type == crate::world::DamageType::Coherence
            || state.monsters[&mid].stats.coherence >= 60)
            && rng.gen_range(0..100) < 25
        {
            if apply_resonance_pulse(cid, &mob_name, state.monsters[&mid].stats.coherence, state, rng) {
                continue;
            }
        }
        let (w_bonus, w_name) = state.monsters.get(&mid)
            .map_or((0, None), |m| mob_weapon_bonus(m, &state.world.object_registry));
        let p_dex = crate::stats::modifier(state.players[&cid].stats.abilities.get(Ability::Dex));
        let hit_chance = (55 + (mob_dex - p_dex) * 5 + (tmpl.combat.attack as i32) * 2).clamp(15, 90);
        if rng.gen_range(0..100) < hit_chance {
            let base = rng.gen_range(tmpl.combat.damage_min..=tmpl.combat.damage_max.max(tmpl.combat.damage_min)) as i32;
            let dmg = (base + mob_str).max(1) as u32 + w_bonus;
            let died = if let Some(p) = state.players.get_mut(&cid) {
                p.core.health = p.core.health.saturating_sub(dmg);
                p.core.health == 0
            } else {
                false
            };
            let msg = match w_name {
                Some(ref wn) => format!("{{r}}{} strikes you with {wn} for {dmg} damage!{{/}}\n", capitalize(&mob_name)),
                None => format!("{{r}}{} hits you for {dmg} damage!{{/}}\n", capitalize(&mob_name)),
            };
            state.push_outbox(cid, msg);
            if died {
                player_defeated(cid, &mob_name, state);
            }
        } else {
            state.push_outbox(cid, format!("{} attacks you and misses.\n", capitalize(&mob_name)));
        }
    }
}

/// Draws ambient coherence to mend a small amount of HP when `coherence >= 50`.
fn maybe_field_mend(mob_id: u32, state: &mut GameState, rng: &mut impl Rng) -> Option<u32> {
    let m = state.monsters.get(&mob_id)?;
    if m.stats.coherence < 50 || m.core.health >= m.core.max_health {
        return None;
    }
    let chance = if m.stats.coherence >= 75 { 35 } else { 20 };
    if rng.gen_range(0..100) >= chance {
        return None;
    }
    let max_heal = if m.stats.coherence >= 75 { 4 } else { 2 };
    let amt = rng.gen_range(1..=max_heal);
    let m = state.monsters.get_mut(&mob_id)?;
    let before = m.core.health;
    m.core.health = (m.core.health + amt).min(m.core.max_health);
    let healed = m.core.health - before;
    (healed > 0).then_some(healed)
}

/// Coherence pulse: light HP damage plus `Exposure` spike and `Composure` dip,
/// stronger against attuned players ("something can read you back") and
/// partially resisted by `WIS` + `Field Sense`. Returns `true` if the player fell.
fn apply_resonance_pulse(
    client_id: u32,
    mob_name: &str,
    mob_coh: u8,
    state: &mut GameState,
    rng: &mut impl Rng,
) -> bool {
    let (attunement, wis_mod, field_sense) = {
        let Some(p) = state.players.get(&client_id) else { return false };
        (
            p.stats.attunement,
            crate::stats::modifier(p.stats.abilities.get(Ability::Wis)),
            p.skills.value("field_sense").points() as i32,
        )
    };
    let resist_chance = (20 + wis_mod * 6 + field_sense).clamp(10, 85);
    let resisted = rng.gen_range(0..100) < resist_chance;
    let dmg = (rng.gen_range(2..=5) + u32::from(mob_coh / 30)).max(1);
    let (mut exp_gain, mut comp_loss) = if attunement >= 40.0 {
        (4.5_f32, 4.0_f32)
    } else if attunement >= 10.0 {
        (3.0_f32, 4.0_f32)
    } else {
        (1.5_f32, 2.0_f32)
    };
    if resisted {
        exp_gain *= 0.5;
        comp_loss *= 0.5;
    }
    let died = {
        let Some(p) = state.players.get_mut(&client_id) else { return false };
        p.core.health = p.core.health.saturating_sub(dmg);
        p.stats.exposure = (p.stats.exposure + exp_gain).clamp(0.0, 100.0);
        p.stats.composure = (p.stats.composure - comp_loss).clamp(0.0, 100.0);
        p.core.health == 0
    };
    let note = if resisted { " (partially resisted)" } else { "" };
    state.push_outbox(client_id, format!(
        "{{M}}{} releases a coherence pulse for {dmg} damage{note}!{{/}} \
         {{K}}(Exposure +{exp_gain:.1}, Composure -{comp_loss:.1}){{/}}\n",
        capitalize(mob_name)
    ));
    if died {
        player_defeated(client_id, mob_name, state);
    }
    true
}

fn kill_mob(
    mob_id: u32,
    tid: &str,
    mob_name: &str,
    loc: PlayerLocation,
    killer: u32,
    killer_name: &str,
    state: &mut GameState,
    rng: &mut impl Rng,
) {
    let wielded = state.monsters.remove(&mob_id)
        .and_then(|mut m| m.equipment.main_hand.take());
    let retarget: Vec<u32> = state.players.iter()
        .filter(|(_, p)| p.combat_target == Some(mob_id))
        .map(|(&pid, _)| pid)
        .collect();
    for pid in retarget {
        let next = next_attacker_here(pid, loc, state);
        if let Some(p) = state.players.get_mut(&pid) {
            p.combat_target = next;
        }
        if let Some(next_id) = next {
            let next_name = state.monsters[&next_id].core.name.clone();
            state.push_outbox(pid, format!("{{y}}You turn to face {next_name}!{{/}}\n"));
        }
    }
    state.push_outbox(killer, format!("{{G}}{} collapses, defeated!{{/}}\n", capitalize(mob_name)));
    tell_others(state, loc, killer, &format!("{killer_name} defeats {mob_name}!\n"));

    // Wielded gear falls directly to the ground so it can be recovered right away.
    if let Some(weapon) = wielded {
        let wname = state.world.object_registry.get(&weapon.template_id)
            .map_or_else(|| weapon.template_id.clone(), |t| t.short.clone());
        match loc {
            PlayerLocation::Area { zone_q, zone_r, area_id } => {
                if let Some(z) = state.world.get_zone_mut(HexCoord::new(zone_q, zone_r))
                    && let Some(a) = z.get_area_mut(area_id)
                {
                    a.objects.push(weapon);
                }
            }
            PlayerLocation::Room { room_id } => {
                if let Some(r) = state.world.rooms.get_mut(&room_id) {
                    r.objects.push(weapon);
                }
            }
        }
        state.push_outbox(killer, format!("{{y}}Dropped: {wname}.{{/}}\n"));
    }

    // Rolled meat, hides and parts stay inside the corpse until skinned/butchered.
    let mut loot = Vec::new();
    if let Some(tmpl) = state.world.mob_registry.get(tid).cloned()
        && tmpl.chance_of_loot > 0
        && rng.gen_range(0..100) < tmpl.chance_of_loot
    {
        for entry in &tmpl.loot_table {
            if state.world.object_registry.contains_key(&entry.template_id)
                && rng.gen_range(0..100) < entry.chance
            {
                let qty = rng.gen_range(entry.qty_min.max(1)..=entry.qty_max.max(entry.qty_min.max(1)));
                let mut obj = ObjectInstance::new(&entry.template_id);
                obj.quantity = qty;
                loot.push(obj);
            }
        }
    }
    let corpse_id = state.corpses.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    state.corpses.push(crate::persist::Corpse {
        id: corpse_id,
        template_id: tid.to_string(),
        name: mob_name.to_string(),
        location: loc,
        loot,
    });
    state.push_outbox(killer, format!("{{K}}The corpse of {mob_name} lies here — 'skin' to harvest it.{{/}}\n"));
}

/// Harvests meat, hides, bones and parts from a corpse using the `butchery` skill.
pub fn cmd_skin(target: Option<&str>, client_id: u32, state: &mut GameState) -> String {
    let mut rng = rand::thread_rng();
    cmd_skin_with_rng(target, client_id, state, &mut rng)
}

fn cmd_skin_with_rng(target: Option<&str>, client_id: u32, state: &mut GameState, rng: &mut impl Rng) -> String {
    let Some((loc, dex_mod, wis_mod, skill_pts)) = state.players.get(&client_id).map(|p| (
        p.core.location,
        crate::stats::modifier(p.stats.abilities.get(Ability::Dex)),
        crate::stats::modifier(p.stats.abilities.get(Ability::Wis)),
        p.skills.value("butchery").points() as i32,
    )) else {
        return String::new();
    };
    let idx = state.corpses.iter().position(|c| {
        if c.location != loc {
            return false;
        }
        let Some(t) = target else { return true };
        "corpse".starts_with(t) || "body".starts_with(t)
            || c.name.to_lowercase().contains(t)
            || state.world.mob_registry.get(&c.template_id).is_some_and(|tmpl| tmpl.matches_name(t))
    });
    let Some(idx) = idx else {
        return match target {
            Some(t) => format!("There is no corpse matching '{t}' here.\n"),
            None => "There is no corpse here to skin.\n".to_string(),
        };
    };
    let corpse = state.corpses.remove(idx);
    let chance = (45 + dex_mod * 4 + wis_mod * 4 + skill_pts).clamp(20, 95);
    let mut harvested = Vec::new();
    let mut ruined = 0usize;
    for obj in corpse.loot {
        if rng.gen_range(0..100) < chance {
            harvested.push(obj);
        } else {
            ruined += 1;
        }
    }
    let gains = state.practise(client_id, "butchery", 20.0);
    let gain_text = if gains.is_empty() { String::new() } else { format!("{}\n", gains.join("\n")) };

    if harvested.is_empty() {
        return if ruined > 0 {
            format!("You work on the corpse of {}, but ruin what was left.\n{gain_text}", corpse.name)
        } else {
            format!("You carefully dress the corpse of {}, but nothing usable remains.\n{gain_text}", corpse.name)
        };
    }
    let names: Vec<String> = harvested.iter().map(|o| {
        let s = state.world.object_registry.get(&o.template_id)
            .map_or_else(|| o.template_id.clone(), |t| t.short.clone());
        if o.quantity > 1 { format!("{s} (x{})", o.quantity) } else { s }
    }).collect();
    if let Some(p) = state.players.get_mut(&client_id) {
        p.inventory.extend(harvested);
    }
    let mut out = format!("{{G}}You skin the corpse of {} and recover: {}.{{/}}\n",
        corpse.name, names.join(", "));
    if ruined > 0 {
        out.push_str(&format!("{{K}}({ruined} part{} damaged in the process.){{/}}\n",
            if ruined == 1 { "" } else { "s" }));
    }
    out.push_str(&gain_text);
    out
}

/// Phase 1 safe respawn (full corpses & cloning stations follow in `design/death.md`).
fn player_defeated(client_id: u32, mob_name: &str, state: &mut GameState) {
    let home = PlayerLocation::room(1);
    for m in state.monsters.values_mut().filter(|m| m.combat_target == Some(client_id)) {
        m.combat_target = None;
    }
    if let Some(p) = state.players.get_mut(&client_id) {
        p.combat_target = None;
        p.core.health = p.core.max_health;
        p.core.location = home;
    }
    let desc = describe_location(client_id, state);
    state.push_outbox(
        client_id,
        format!(
            "{{*}}{{R}}You fall to {mob_name}!{{/}}\n\
             {{y}}(Phase 1 safe respawn: full corpses & cloning follow in design/death.md.){{/}}\n\n{desc}"
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;
    use crate::world::{CombatStats, DamageType, FoodChainTier};
    use rand::SeedableRng;

    fn test_tmpl(aggro: bool, calls_help: bool) -> MonsterTemplate {
        MonsterTemplate {
            id: "stalker".into(), names: vec!["stalker".into()], short: "a reed stalker".into(),
            description: "Lean hunter.".into(), room_look: "A reed stalker crouches.".into(),
            health_min: 10, health_max: 10,
            combat: CombatStats {
                attack: 2, defense: 1, damage_min: 1, damage_max: 2,
                attack_type: DamageType::Physical, xp_value: 10,
                resistances: vec![], immunities: vec![],
            },
            stationary: false, wanders: false, aggressive: aggro,
            follows_aggressive: false, calls_for_help: calls_help,
            detection_range: 1, flee_threshold: 0, faction: None, respawn_secs: 0,
            chance_of_loot: 0, loot_table: vec![], food_chain_tier: FoodChainTier::Predator,
            generated: false, equipment: vec![], teaches: None, lifecycle: None, stat_ranges: None,
        }
    }

    #[test]
    fn mob_stats_roll_and_modifier_curve_match_players() {
        assert_eq!(MobStats::modifier(10), 0);
        assert_eq!(MobStats::modifier(8), -1);
        assert_eq!(MobStats::modifier(14), 2);
        let tmpl = test_tmpl(false, false);
        let mut rng = rand::rngs::StdRng::seed_from_u64(42);
        let s = MobStats::roll(&tmpl, 80, &mut rng);
        assert!(s.str >= 11 && s.str <= 15 && s.coherence == 80);
    }

    #[test]
    fn kill_engages_pulls_packmates_and_tick_defeats_mob() {
        let mut s = make_state();
        let loc = PlayerLocation::area(HexCoord::new(0, 0), 1);
        let tmpl = test_tmpl(false, true);
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());
        s.monsters.insert(1, MonsterInstance::spawn(1, &tmpl, loc));
        s.monsters.insert(2, MonsterInstance::spawn(2, &tmpl, loc));
        s.players.get_mut(&CLIENT).unwrap().core.location = loc;

        let out = execute(Command::Kill("stalker".into()), CLIENT, &mut s).0;
        assert!(out.contains("You attack a reed stalker") && out.contains("rushes in"), "{out}");
        assert_eq!(s.monsters[&1].combat_target, Some(CLIENT));
        assert_eq!(s.monsters[&2].combat_target, Some(CLIENT));

        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        for _ in 0..40 {
            if !s.monsters.contains_key(&1) { break; }
            tick_combat_with_rng(&mut s, &mut rng);
        }
        assert!(!s.monsters.contains_key(&1), "mob should be defeated");
    }

    #[test]
    fn flee_remembers_attacker_and_smart_mob_considers_before_aggro() {
        let mut s = make_state();
        let loc = PlayerLocation::area(HexCoord::new(0, 0), 1);
        let tmpl = test_tmpl(true, false);
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());
        let mut m = MonsterInstance::spawn(1, &tmpl, loc);
        m.stats.int = 12;
        m.core.health = 5;
        s.monsters.insert(1, m);
        s.players.get_mut(&CLIENT).unwrap().core.location = loc;
        s.players.get_mut(&CLIENT).unwrap().core.health = 100;

        check_aggro(CLIENT, &mut s);
        assert_eq!(s.monsters[&1].combat_target, None, "clever outmatched mob holds back");

        s.monsters.get_mut(&1).unwrap().stats.int = 4;
        check_aggro(CLIENT, &mut s);
        assert_eq!(s.monsters[&1].combat_target, Some(CLIENT), "low-INT aggro mob attacks on sight");
    }

    #[test]
    fn resonance_pulse_hits_harder_when_attuned_and_field_mend_needs_coherence() {
        let mut s = make_state();
        let loc = PlayerLocation::area(HexCoord::new(0, 0), 1);
        let tmpl = test_tmpl(false, false);
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());
        let mut m = MonsterInstance::spawn(1, &tmpl, loc);
        m.stats.coherence = 30;
        m.core.health = 5;
        s.monsters.insert(1, m);
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        assert_eq!(maybe_field_mend(1, &mut s, &mut rng), None, "low coherence cannot mend");
        s.monsters.get_mut(&1).unwrap().stats.coherence = 85;
        let healed_any = (0..30).any(|_| maybe_field_mend(1, &mut s, &mut rng).is_some());
        assert!(healed_any, "high coherence mob can mend");

        s.players.get_mut(&CLIENT).unwrap().stats.attunement = 45.0;
        s.players.get_mut(&CLIENT).unwrap().stats.exposure = 0.0;
        s.players.get_mut(&CLIENT).unwrap().stats.composure = 100.0;
        s.players.get_mut(&CLIENT).unwrap().core.health = 50;
        apply_resonance_pulse(CLIENT, "a field prowler", 90, &mut s, &mut rng);
        let p = &s.players[&CLIENT];
        assert!(p.core.health < 50 && p.stats.exposure > 0.0 && p.stats.composure < 100.0);
    }

    #[test]
    fn scan_lists_adjacent_creatures_by_name_only() {
        let mut s = make_state();
        let here = start_loc();
        let dest = PlayerLocation::area(HexCoord::new(0, 0), 2);
        let tmpl = test_tmpl(false, false);
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());
        s.players.get_mut(&CLIENT).unwrap().core.location = here;

        let empty = cmd_scan(CLIENT, &s);
        assert!(empty.contains("no creatures nearby"), "{empty}");

        s.monsters.insert(1, MonsterInstance::spawn(1, &tmpl, dest));
        let found = cmd_scan(CLIENT, &s);
        assert!(found.contains("north") && found.contains("a reed stalker"), "{found}");
        assert!(!found.contains("HP") && !found.contains("#1"), "name only: {found}");

        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        let from_room = cmd_scan(CLIENT, &s);
        assert!(from_room.contains("south") && from_room.contains("a reed stalker"), "{from_room}");
    }

    #[test]
    fn smart_mob_arms_scavenges_and_drops_weapon() {
        let mut s = make_state();
        let loc = start_loc();
        let knife = crate::world::object::ObjectTemplate {
            id: "knife".into(), names: vec!["knife".into()], short: "a rust-spotted knife".into(),
            room_look: "A knife lies here.".into(), description: "Sharp.".into(),
            look: None, read: None,
            category: crate::world::object::ObjectCategory::Weapon,
            weight: Weight::Light, volume: Default::default(), material: Default::default(),
            flags: vec![], value: 10, equip_slot: None, health_restore: 0,
            consume_message: None, treatment: None, study: None, teaches: None,
            capacity: 0, state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        };
        s.world.object_registry.insert("knife".into(), knife);
        let tmpl = test_tmpl(false, false);
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());

        let mut dumb = MonsterInstance::spawn(1, &tmpl, loc);
        dumb.stats.int = 4;
        let mut rng = rand::rngs::StdRng::seed_from_u64(3);
        arm_if_smart(&mut dumb, &s.world.object_registry, &mut rng);
        assert!(dumb.equipment.main_hand.is_none(), "low-INT mob never arms on spawn");

        let mut smart = MonsterInstance::spawn(2, &tmpl, loc);
        smart.stats.int = 15;
        let armed_any = (0..20).any(|_| {
            smart.equipment.main_hand = None;
            arm_if_smart(&mut smart, &s.world.object_registry, &mut rng);
            smart.equipment.main_hand.is_some()
        });
        assert!(armed_any, "INT 15+ mob can spawn armed");

        // Floor scavenging + consider bonus + drop on death.
        smart.equipment.main_hand = None;
        s.monsters.insert(2, smart);
        s.world.get_zone_mut(HexCoord::new(0, 0)).unwrap()
            .get_area_mut(1).unwrap().objects.push(ObjectInstance::new("knife"));
        let unarmed_score = consider_score(&s.players[&CLIENT], &s.monsters[&2], &tmpl, &s);
        assert_eq!(maybe_scavenge_weapon(2, loc, &mut s).as_deref(), Some("a rust-spotted knife"));
        let armed_score = consider_score(&s.players[&CLIENT], &s.monsters[&2], &tmpl, &s);
        assert!(armed_score < unarmed_score, "armed mob is tougher in consider");

        kill_mob(2, "stalker", "a reed stalker", loc, CLIENT, "Tester", &mut s, &mut rng);
        let floor = &s.world.get_zone(HexCoord::new(0, 0)).unwrap().get_area(1).unwrap().objects;
        assert!(floor.iter().any(|o| o.template_id == "knife"), "wielded weapon drops on death");
    }

    #[test]
    fn kill_leaves_corpse_and_skin_harvests_with_butchery() {
        let mut s = make_state();
        let loc = start_loc();
        let meat = crate::world::object::ObjectTemplate {
            id: "raw_meat".into(), names: vec!["meat".into()], short: "a strip of raw meat".into(),
            room_look: "Raw meat lies here.".into(), description: "Edible once cooked.".into(),
            look: None, read: None,
            category: crate::world::object::ObjectCategory::Consumable,
            weight: Weight::Light, volume: Default::default(), material: Default::default(),
            flags: vec![], value: 5, equip_slot: None, health_restore: 0,
            consume_message: None, treatment: None, study: None, teaches: None,
            capacity: 0, state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        };
        s.world.object_registry.insert("raw_meat".into(), meat);
        let mut tmpl = test_tmpl(false, false);
        tmpl.chance_of_loot = 100;
        tmpl.loot_table = vec![crate::world::LootEntry {
            template_id: "raw_meat".into(), chance: 100, qty_min: 1, qty_max: 1,
        }];
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());
        s.monsters.insert(1, MonsterInstance::spawn(1, &tmpl, loc));
        s.players.get_mut(&CLIENT).unwrap().core.location = loc;
        s.players.get_mut(&CLIENT).unwrap().skills.set_value("butchery", crate::skills::Tenths::from_points(50.0));

        let mut rng = rand::rngs::StdRng::seed_from_u64(9);
        kill_mob(1, "stalker", "a reed stalker", loc, CLIENT, "Tester", &mut s, &mut rng);
        assert_eq!(s.corpses.len(), 1, "corpse remains on the floor");
        assert!(s.corpses[0].loot.iter().any(|o| o.template_id == "raw_meat"));
        let floor = &s.world.get_zone(HexCoord::new(0, 0)).unwrap().get_area(1).unwrap().objects;
        assert!(!floor.iter().any(|o| o.template_id == "raw_meat"), "loot stays inside corpse");

        let out = cmd_skin_with_rng(Some("grazer"), CLIENT, &mut s, &mut rng);
        assert!(out.contains("no corpse matching"), "{out}");
        let out = cmd_skin_with_rng(Some("stalker"), CLIENT, &mut s, &mut rng);
        assert!(out.contains("raw meat"), "{out}");
        assert!(s.corpses.is_empty(), "corpse removed after skinning");
        assert!(s.players[&CLIENT].inventory.iter().any(|o| o.template_id == "raw_meat"));
    }

    #[test]
    fn killing_one_packmate_retargets_the_next_and_flee_works() {
        let mut s = make_state();
        let loc = start_loc();
        let tmpl = test_tmpl(false, true);
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());
        s.monsters.insert(1, MonsterInstance::spawn(1, &tmpl, loc));
        s.monsters.insert(2, MonsterInstance::spawn(2, &tmpl, loc));
        s.players.get_mut(&CLIENT).unwrap().core.location = loc;

        execute(Command::Kill("stalker".into()), CLIENT, &mut s);
        assert_eq!(s.players[&CLIENT].combat_target, Some(1));
        assert_eq!(s.monsters[&2].combat_target, Some(CLIENT));

        let mut rng = rand::rngs::StdRng::seed_from_u64(5);
        kill_mob(1, "stalker", "a reed stalker", loc, CLIENT, "Tester", &mut s, &mut rng);
        assert_eq!(s.players[&CLIENT].combat_target, Some(2), "auto-retargets remaining attacker");

        // Even if combat_target is somehow None, fleeing while attacked must still engage flee.
        s.players.get_mut(&CLIENT).unwrap().combat_target = None;
        let out = cmd_flee(None, CLIENT, &mut s);
        assert!(!out.contains("not fighting anything"), "{out}");
    }

    #[test]
    fn calm_requires_build_and_stops_fighting_and_grudges() {
        let mut s = make_state();
        let loc = start_loc();
        let tmpl = test_tmpl(false, true);
        s.world.mob_registry.insert("stalker".into(), tmpl.clone());
        s.monsters.insert(1, MonsterInstance::spawn(1, &tmpl, loc));
        s.players.get_mut(&CLIENT).unwrap().core.location = loc;
        execute(Command::Kill("stalker".into()), CLIENT, &mut s);

        let denied = cmd_calm(CLIENT, &mut s);
        assert!(denied.contains("Permission denied"), "{denied}");

        s.players.get_mut(&CLIENT).unwrap().roles.insert("admin".into());
        let out = cmd_calm(CLIENT, &mut s);
        assert!(out.contains("All fighting stops"), "{out}");
        assert_eq!(s.players[&CLIENT].combat_target, None);
        assert_eq!(s.monsters[&1].combat_target, None);
        assert!(s.monsters[&1].memory.is_empty());
    }

    #[test]
    fn flee_works_out_of_combat_and_requires_stamina() {
        let mut s = make_state();
        let loc = start_loc();
        s.players.get_mut(&CLIENT).unwrap().core.location = loc;
        s.players.get_mut(&CLIENT).unwrap().stats.stamina = FLEE_STAMINA_COST - 1;
        let exhausted = cmd_flee(Some(Direction::North), CLIENT, &mut s);
        assert!(exhausted.contains("too exhausted to flee"), "{exhausted}");
        assert_eq!(s.players[&CLIENT].core.location, loc);

        s.players.get_mut(&CLIENT).unwrap().stats.stamina = FLEE_STAMINA_COST + 3;
        let bolted = cmd_flee(Some(Direction::North), CLIENT, &mut s);
        assert!(bolted.contains("You bolt north!"), "{bolted}");
        assert_eq!(s.players[&CLIENT].stats.stamina, 3);
        assert_eq!(s.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
    }

    #[test]
    fn rest_sleep_and_stand_recover_vitals_on_tick() {
        use crate::mob::player::Posture;
        let mut s = make_state();
        let loc = start_loc();
        let p = s.players.get_mut(&CLIENT).unwrap();
        p.core.location = loc;
        p.core.max_health = 50;
        p.core.health = 20;
        p.stats.stamina = 10;
        p.stats.composure = 50.0;

        assert!(cmd_rest(CLIENT, &mut s).contains("sit down and rest"));
        assert_eq!(s.players[&CLIENT].posture, Posture::Resting);
        s.tick();
        assert_eq!(s.players[&CLIENT].core.health, 22);
        assert_eq!(s.players[&CLIENT].stats.stamina, 16);
        assert_eq!(s.players[&CLIENT].stats.composure, 51.0);

        assert!(cmd_sleep(CLIENT, &mut s).contains("drift off to sleep"));
        assert_eq!(s.players[&CLIENT].posture, Posture::Sleeping);
        s.tick();
        assert_eq!(s.players[&CLIENT].core.health, 27);
        assert_eq!(s.players[&CLIENT].stats.stamina, 28);
        assert_eq!(s.players[&CLIENT].stats.composure, 53.5);

        assert!(cmd_stand(CLIENT, &mut s).contains("wake and get to your feet"));
        assert_eq!(s.players[&CLIENT].posture, Posture::Standing);
    }
}
