//! Living mob ecology: aging, life-stage transitions, natural death, mating
//! with offspring, and region-based dynamic spawning (zone files say *what*
//! can spawn; this engine decides *where* based on wildness and capacity).
//! Runs on `GameState::tick()` only while the server is running (no offline
//! catch-up). See `design/mobs.md`.

use std::collections::HashMap;

use rand::Rng;

use super::*;
use crate::mob::MonsterInstance;
use crate::world::{EvolutionStage, LifeStage, PlayerLocation};

/// Base probability per tick that a zone with a `spawn_pool` and spare room
/// spawns a new individual into a wild-weighted outdoor area.
const REGION_SPAWN_CHANCE_PER_TICK: f64 = 0.05;

/// Higher weight for wilder areas so wildlife favours untrodden ground over
/// busy roads and settlements.
fn wildness_weight(stage: EvolutionStage) -> u32 {
    match stage {
        EvolutionStage::Pristine => 10,
        EvolutionStage::Marked   => 7,
        EvolutionStage::Path     => 5,
        EvolutionStage::Footpath => 4,
        EvolutionStage::Trail    => 2,
        EvolutionStage::Road     => 1,
    }
}

/// Counts living creatures in each zone (by `HexCoord`).
fn zone_populations(state: &GameState) -> HashMap<HexCoord, usize> {
    let mut counts = HashMap::new();
    for m in state.monsters.values().filter(|m| !m.dead) {
        if let PlayerLocation::Area { zone_q, zone_r, .. } = m.core.location {
            *counts.entry(HexCoord::new(zone_q, zone_r)).or_insert(0) += 1;
        }
    }
    counts
}

fn next_monster_id(state: &GameState) -> u32 {
    state.monsters.keys().copied().max().unwrap_or(0) + 1
}

/// Notifies every player currently at `loc`.
fn tell_place(state: &mut GameState, loc: PlayerLocation, text: &str) {
    let ids: Vec<u32> = state.players.iter()
        .filter(|(_, p)| p.core.location == loc)
        .map(|(&id, _)| id)
        .collect();
    for id in ids {
        state.push_outbox(id, text.to_string());
    }
}

/// Advances all living creatures by `elapsed_real_secs` of active server time.
pub fn tick_ecology(state: &mut GameState, elapsed_real_secs: f64) {
    if elapsed_real_secs <= 0.0 {
        return;
    }
    let secs_per_game_day = (state.time_cfg.real_minutes_per_game_day.max(1) as f64) * 60.0;
    let elapsed_game_secs = elapsed_real_secs * (86_400.0 / secs_per_game_day);
    let mut rng = rand::thread_rng();
    tick_ecology_with_rng(state, elapsed_game_secs, &mut rng);
}

pub(super) fn tick_ecology_with_rng(state: &mut GameState, elapsed_game_secs: f64, rng: &mut impl Rng) {
    let mut died: Vec<(u32, PlayerLocation, String)> = Vec::new();
    let mut matured: Vec<(PlayerLocation, String, String)> = Vec::new();

    // 1. Age, stage transitions, cooldown decay, natural death.
    let ids: Vec<u32> = state.monsters.keys().copied().collect();
    for id in ids {
        let Some(tmpl) = state.monsters.get(&id)
            .and_then(|m| state.world.mob_registry.get(&m.template_id))
            .cloned()
        else {
            continue;
        };
        let lc = tmpl.effective_lifecycle();
        let Some(m) = state.monsters.get_mut(&id) else { continue };
        if m.dead {
            continue;
        }
        m.age_game_secs += elapsed_game_secs;
        if m.mate_cooldown_game_secs > 0.0 {
            m.mate_cooldown_game_secs = (m.mate_cooldown_game_secs - elapsed_game_secs).max(0.0);
        }
        let age_days = m.age_game_secs / 86_400.0;
        if age_days >= lc.lifespan_days {
            died.push((id, m.core.location, m.core.name.clone()));
            continue;
        }
        let new_stage = lc.stage_for_age(age_days);
        if new_stage != m.stage {
            let old_name = m.core.name.clone();
            m.apply_stage(&tmpl, new_stage);
            matured.push((m.core.location, old_name, m.core.name.clone()));
        }
    }

    for (id, loc, name) in died {
        state.monsters.remove(&id);
        tell_place(state, loc, &format!("{name} collapses quietly and grows still.\n"));
    }
    for (loc, old_name, new_name) in matured {
        tell_place(state, loc, &format!("{old_name} has grown into {new_name}.\n"));
    }

    // 2. Mating (any two eligible Adults of the same species in the same outdoor area).
    let mut zone_pop = zone_populations(state);
    let mut groups: HashMap<(PlayerLocation, String), Vec<u32>> = HashMap::new();
    for (&id, m) in &state.monsters {
        if m.dead || m.stage != LifeStage::Adult || m.mate_cooldown_game_secs > 0.0 {
            continue;
        }
        if !matches!(m.core.location, PlayerLocation::Area { .. }) {
            continue;
        }
        groups.entry((m.core.location, m.template_id.clone())).or_default().push(id);
    }
    let mut group_keys: Vec<_> = groups.into_iter().collect();
    group_keys.sort_by_key(|((loc, tid), _)| (format!("{loc:?}"), tid.clone()));

    let mut births: Vec<(PlayerLocation, String, Vec<u32>, u8, f64)> = Vec::new();
    for ((loc, tid), mut adults) in group_keys {
        if adults.len() < 2 {
            continue;
        }
        let PlayerLocation::Area { zone_q, zone_r, .. } = loc else { continue };
        let coord = HexCoord::new(zone_q, zone_r);
        let Some(zone) = state.world.get_zone(coord) else { continue };
        let cap = zone.effective_capacity();
        let pop = *zone_pop.get(&coord).unwrap_or(&0);
        if pop >= cap {
            continue;
        }
        let Some(tmpl) = state.world.mob_registry.get(&tid) else { continue };
        let lc = tmpl.effective_lifecycle();
        adults.sort_unstable();
        let (a, b) = (adults[0], adults[1]);
        let min_l = lc.litter_min.max(1);
        let max_l = lc.litter_max.max(min_l);
        let room = (cap - pop).min(u8::MAX as usize) as u8;
        let count = rng.gen_range(min_l..=max_l).min(room);
        if count > 0 {
            births.push((loc, tid, vec![a, b], count, lc.mate_cooldown_days * 86_400.0));
            *zone_pop.entry(coord).or_insert(0) += count as usize;
        }
    }

    for (loc, tid, parents, count, cooldown_secs) in births {
        let Some(tmpl) = state.world.mob_registry.get(&tid).cloned() else { continue };
        for &pid in &parents {
            if let Some(p) = state.monsters.get_mut(&pid) {
                p.mate_cooldown_game_secs = cooldown_secs;
            }
        }
        for _ in 0..count {
            let id = next_monster_id(state);
            let child = MonsterInstance::spawn_offspring(id, &tmpl, loc, parents.clone());
            state.monsters.insert(id, child);
        }
        let label = LifeStage::Juvenile.display_name(&tmpl.short);
        if count == 1 {
            tell_place(state, loc, &format!("{label} is born nearby.\n"));
        } else {
            tell_place(state, loc, &format!("{count} young creatures appear beside their parents.\n"));
        }
    }

    // 3. Region-based dynamic spawning from each zone's `spawn_pool`.
    let zone_coords: Vec<HexCoord> = state.world.zones().map(|z| z.coord).collect();
    for coord in zone_coords {
        let (pool, cap, candidates, zone_coherence) = {
            let Some(zone) = state.world.get_zone(coord) else { continue };
            if zone.spawn_pool.is_empty() {
                continue;
            }
            let candidates: Vec<(u32, u32)> = zone.areas()
                .map(|a| (a.id, wildness_weight(a.evolution.stage)))
                .filter(|&(_, w)| w > 0)
                .collect();
            (zone.spawn_pool.clone(), zone.effective_capacity(), candidates, zone.coherence)
        };
        let pop = *zone_pop.get(&coord).unwrap_or(&0);
        if pop >= cap || candidates.is_empty() {
            continue;
        }
        if !rng.gen_bool(REGION_SPAWN_CHANCE_PER_TICK) {
            continue;
        }
        if let Some((tid, area_id)) = pick_spawn(&pool, &candidates, &state.world.mob_registry, rng) {
            let loc = PlayerLocation::area(coord, area_id);
            let tmpl = state.world.mob_registry[&tid].clone();
            let id = next_monster_id(state);
            let mut inst = MonsterInstance::spawn_with_coherence(id, &tmpl, loc, zone_coherence, rng)
                .dressed(&tmpl, &state.world.object_registry);
            super::combat::arm_if_smart(&mut inst, &state.world.object_registry, rng);
            let name = inst.core.name.clone();
            state.monsters.insert(id, inst);
            tell_place(state, loc, &format!("{name} wanders into the area.\n"));
        }
    }
}

fn pick_spawn(
    pool: &[crate::world::ZoneSpawn],
    candidates: &[(u32, u32)],
    registry: &crate::world::MobRegistry,
    rng: &mut impl Rng,
) -> Option<(String, u32)> {
    let valid: Vec<(&str, u32)> = pool.iter()
        .filter(|s| s.weight > 0 && registry.contains_key(&s.template_id))
        .map(|s| (s.template_id.as_str(), s.weight))
        .collect();
    let total_s: u32 = valid.iter().map(|&(_, w)| w).sum();
    let total_a: u32 = candidates.iter().map(|&(_, w)| w).sum();
    if total_s == 0 || total_a == 0 {
        return None;
    }
    let mut roll_s = rng.gen_range(0..total_s);
    let mut tid = valid[0].0;
    for &(t, w) in &valid {
        if roll_s < w {
            tid = t;
            break;
        }
        roll_s -= w;
    }
    let mut roll_a = rng.gen_range(0..total_a);
    let mut area_id = candidates[0].0;
    for &(a, w) in candidates {
        if roll_a < w {
            area_id = a;
            break;
        }
        roll_a -= w;
    }
    Some((tid.to_string(), area_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;
    use crate::world::{CombatStats, DamageType, FoodChainTier, MonsterTemplate, ZoneSpawn};
    use rand::SeedableRng;

    fn grazer_tmpl() -> MonsterTemplate {
        MonsterTemplate {
            id: "grazer".into(),
            names: vec!["grazer".into()],
            short: "a dusk grazer".into(),
            description: "A three-legged grazer.".into(),
            room_look: "A dusk grazer crops the purple moss.".into(),
            health_min: 10, health_max: 20,
            combat: CombatStats {
                attack: 2, defense: 1, damage_min: 1, damage_max: 2,
                attack_type: DamageType::Physical, xp_value: 5,
                resistances: vec![], immunities: vec![],
            },
            stationary: false, wanders: false, aggressive: false,
            follows_aggressive: false, calls_for_help: false,
            detection_range: 1, flee_threshold: 0,
            faction: None, respawn_secs: 0,
            chance_of_loot: 0, loot_table: vec![],
            food_chain_tier: FoodChainTier::Grazer,
            generated: false, equipment: vec![], teaches: None, lifecycle: None, stat_ranges: None,
        }
    }

    fn state_with_grazer() -> GameState {
        let mut s = make_state();
        s.world.mob_registry.insert("grazer".into(), grazer_tmpl());
        s
    }

    #[test]
    fn creature_ages_through_stages_and_dies_of_old_age() {
        let mut s = state_with_grazer();
        let tmpl = s.world.mob_registry["grazer"].clone();
        let loc = PlayerLocation::area(HexCoord::new(0, 0), 1);
        let child = MonsterInstance::spawn_offspring(1, &tmpl, loc, vec![]);
        assert_eq!(child.stage, LifeStage::Juvenile);
        assert_eq!(child.core.name, "a young dusk grazer");
        assert_eq!(child.core.max_health, 8);
        s.monsters.insert(1, child);

        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        // 3 game days -> Adult
        tick_ecology_with_rng(&mut s, 3.0 * 86_400.0, &mut rng);
        assert_eq!(s.monsters[&1].stage, LifeStage::Adult);
        assert_eq!(s.monsters[&1].core.max_health, 20);
        // +18 game days (21 total) -> Elder
        tick_ecology_with_rng(&mut s, 18.0 * 86_400.0, &mut rng);
        assert_eq!(s.monsters[&1].stage, LifeStage::Elder);
        assert_eq!(s.monsters[&1].core.name, "an elder dusk grazer");
        assert_eq!(s.monsters[&1].core.max_health, 16);
        // +5 game days (26 total > 25 lifespan) -> natural death
        tick_ecology_with_rng(&mut s, 5.0 * 86_400.0, &mut rng);
        assert!(!s.monsters.contains_key(&1));
    }

    #[test]
    fn two_adults_mate_and_respect_cooldown_and_capacity() {
        let mut s = state_with_grazer();
        let coord = HexCoord::new(0, 0);
        s.world.zones_mut().find(|z| z.coord == coord).unwrap().carrying_capacity = Some(3);
        let tmpl = s.world.mob_registry["grazer"].clone();
        let loc = PlayerLocation::area(coord, 1);
        s.monsters.insert(1, MonsterInstance::spawn(1, &tmpl, loc));
        s.monsters.insert(2, MonsterInstance::spawn(2, &tmpl, loc));

        let mut rng = rand::rngs::StdRng::seed_from_u64(2);
        tick_ecology_with_rng(&mut s, 10.0, &mut rng);
        assert_eq!(s.monsters.len(), 3, "capped at carrying capacity 3");
        let child = s.monsters.values().find(|m| m.stage == LifeStage::Juvenile).expect("offspring born");
        assert_eq!(child.parent_ids, vec![1, 2]);
        assert!(s.monsters[&1].mate_cooldown_game_secs > 0.0);
        assert!(s.monsters[&2].mate_cooldown_game_secs > 0.0);
    }

    #[test]
    fn pick_spawn_respects_wild_areas_and_pool() {
        let s = state_with_grazer();
        let pool = vec![ZoneSpawn { template_id: "grazer".into(), weight: 10 }];
        let candidates = vec![(1, wildness_weight(EvolutionStage::Pristine))];
        let mut rng = rand::rngs::StdRng::seed_from_u64(3);
        let picked = pick_spawn(&pool, &candidates, &s.world.mob_registry, &mut rng).unwrap();
        assert_eq!(picked, ("grazer".to_string(), 1));
        assert!(wildness_weight(EvolutionStage::Pristine) > wildness_weight(EvolutionStage::Road));
        assert!(wildness_weight(EvolutionStage::Marked) > wildness_weight(EvolutionStage::Trail));
    }
}
