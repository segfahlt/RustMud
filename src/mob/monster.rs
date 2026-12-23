use crate::world::{LifeStage, MobStats, MonsterTemplate, PlayerLocation};
use super::core::MobCore;
use super::Mobile;

const MAX_MEMORY: usize = 8;

pub struct MonsterInstance {
    pub id:                      u32,
    pub template_id:             String,
    pub core:                    MobCore,
    /// Client id of the player this mob is currently fighting.
    pub combat_target:           Option<u32>,
    /// Location this instance originated from.
    pub spawn_point:             PlayerLocation,
    /// True while the mob is dead awaiting cleanup.
    pub dead:                    bool,
    /// Ticks remaining until respawn. 0 when alive or respawn disabled.
    pub respawn_ticks:           u32,
    pub equipment:               crate::mob::player::Equipment,
    /// Age in in-game seconds (ticks only while the server runs).
    pub age_game_secs:           f64,
    pub stage:                   LifeStage,
    /// Remaining in-game seconds before this adult can mate again.
    pub mate_cooldown_game_secs: f64,
    /// Parent instance ids for offspring born in the world.
    pub parent_ids:              Vec<u32>,
    /// Individual rolled stats (shared 6-stat model + coherence).
    pub stats:                   MobStats,
    /// `character_id`s that attacked this individual (dies with it).
    pub memory:                  Vec<String>,
}

impl MonsterInstance {
    pub fn spawn(id: u32, template: &MonsterTemplate, location: PlayerLocation) -> Self {
        let mut rng = rand::thread_rng();
        Self::spawn_with_coherence(id, template, location, 50, &mut rng)
    }

    pub fn spawn_with_coherence(
        id: u32,
        template: &MonsterTemplate,
        location: PlayerLocation,
        zone_coherence: u8,
        rng: &mut impl rand::Rng,
    ) -> Self {
        let lc = template.effective_lifecycle();
        let stage = LifeStage::Adult;
        let max_hp = ((template.health_max as f32) * stage.hp_scale()).round().max(1.0) as u32;
        let core = MobCore::new(id, &stage.display_name(&template.short), max_hp, location);
        MonsterInstance {
            id,
            template_id: template.id.clone(),
            core,
            combat_target: None,
            spawn_point: location,
            dead: false,
            respawn_ticks: 0,
            equipment: Default::default(),
            age_game_secs: lc.juvenile_days * 86_400.0,
            stage,
            mate_cooldown_game_secs: 0.0,
            parent_ids: Vec::new(),
            stats: MobStats::roll(template, zone_coherence, rng),
            memory: Vec::new(),
        }
    }

    pub fn spawn_offspring(id: u32, template: &MonsterTemplate, location: PlayerLocation, parents: Vec<u32>) -> Self {
        let mut rng = rand::thread_rng();
        let stage = LifeStage::Juvenile;
        let max_hp = ((template.health_max as f32) * stage.hp_scale()).round().max(1.0) as u32;
        let core = MobCore::new(id, &stage.display_name(&template.short), max_hp, location);
        MonsterInstance {
            id,
            template_id: template.id.clone(),
            core,
            combat_target: None,
            spawn_point: location,
            dead: false,
            respawn_ticks: 0,
            equipment: Default::default(),
            age_game_secs: 0.0,
            stage,
            mate_cooldown_game_secs: 0.0,
            parent_ids: parents,
            stats: MobStats::roll(template, 50, &mut rng),
            memory: Vec::new(),
        }
    }

    pub fn remember_attacker(&mut self, character_id: &str) {
        if self.memory.iter().any(|id| id == character_id) {
            return;
        }
        if self.memory.len() >= MAX_MEMORY {
            self.memory.remove(0);
        }
        self.memory.push(character_id.to_string());
    }

    pub fn remembers(&self, character_id: &str) -> bool {
        self.memory.iter().any(|id| id == character_id)
    }

    /// Updates life stage, displayed name, and scaled HP while preserving ratio.
    pub fn apply_stage(&mut self, template: &MonsterTemplate, new_stage: LifeStage) {
        if self.stage == new_stage {
            return;
        }
        let ratio = if self.core.max_health > 0 {
            self.core.health as f32 / self.core.max_health as f32
        } else {
            1.0
        };
        self.stage = new_stage;
        let new_max = ((template.health_max as f32) * new_stage.hp_scale()).round().max(1.0) as u32;
        self.core.max_health = new_max;
        self.core.health = ((new_max as f32) * ratio).round().clamp(1.0, new_max as f32) as u32;
        self.core.name = new_stage.display_name(&template.short);
    }

    /// Puts on what its template wears; anything that cannot be worn was
    /// already reported when the world was checked.
    pub fn dressed(mut self, template: &MonsterTemplate, registry: &crate::world::ObjectRegistry) -> Self {
        self.equipment = crate::mob::player::Equipment::outfit(&template.equipment, registry).0;
        self
    }
}

impl Mobile for MonsterInstance {
    fn core(&self) -> &MobCore { &self.core }
    fn core_mut(&mut self) -> &mut MobCore { &mut self.core }

    fn describe(&self) -> String {
        format!("{} ({}/{} HP)", self.core.name, self.core.health, self.core.max_health)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{CombatStats, DamageType, HexCoord};

    fn loc() -> PlayerLocation {
        PlayerLocation::area(HexCoord::new(0, 0), 1)
    }

    fn make_template(id: &str, hp_min: u32, hp_max: u32) -> MonsterTemplate {
        MonsterTemplate {
            id:          id.to_string(),
            names:       vec![id.to_string()],
            short:       format!("a {id}"),
            description: format!("A {id}."),
            room_look:   format!("A {id} lurks here."),
            health_min:  hp_min,
            health_max:  hp_max,
            combat: CombatStats {
                attack: 5, defense: 2, damage_min: 1, damage_max: 4,
                attack_type: DamageType::Physical,
                xp_value: 10,
                resistances: vec![],
                immunities: vec![],
            },
            stationary: false, wanders: false, aggressive: false,
            follows_aggressive: false, calls_for_help: false,
            detection_range: 1, flee_threshold: 0,
            faction: None, respawn_secs: 60,
            chance_of_loot: 50, loot_table: vec![],
            food_chain_tier: crate::world::FoodChainTier::Grazer,
            generated: false,
            equipment: Vec::new(),
            teaches: None,
            lifecycle: None,
            stat_ranges: None,
        }
    }

    #[test]
    fn spawn_sets_health_from_template_max() {
        let tmpl = make_template("creeper", 20, 40);
        let inst = MonsterInstance::spawn(1, &tmpl, loc());
        assert_eq!(inst.core.health, 40);
        assert_eq!(inst.core.max_health, 40);
    }

    #[test]
    fn spawn_copies_template_id() {
        let tmpl = make_template("creeper", 20, 40);
        let inst = MonsterInstance::spawn(1, &tmpl, loc());
        assert_eq!(inst.template_id, "creeper");
    }

    #[test]
    fn spawn_sets_name_from_short() {
        let tmpl = make_template("creeper", 20, 40);
        let inst = MonsterInstance::spawn(1, &tmpl, loc());
        assert_eq!(inst.core.name, "a creeper");
    }

    #[test]
    fn spawn_starts_alive_no_target() {
        let tmpl = make_template("creeper", 20, 40);
        let inst = MonsterInstance::spawn(1, &tmpl, loc());
        assert!(!inst.dead);
        assert!(inst.combat_target.is_none());
    }

    #[test]
    fn spawn_point_matches_location() {
        let tmpl = make_template("creeper", 20, 40);
        let inst = MonsterInstance::spawn(1, &tmpl, loc());
        assert_eq!(inst.spawn_point, loc());
    }

    #[test]
    fn mobile_trait_name() {
        let tmpl = make_template("thorn", 10, 10);
        let inst = MonsterInstance::spawn(2, &tmpl, loc());
        assert_eq!(inst.name(), "a thorn");
    }

    #[test]
    fn mobile_trait_health() {
        let tmpl = make_template("thorn", 10, 30);
        let inst = MonsterInstance::spawn(2, &tmpl, loc());
        assert_eq!(inst.health(), 30);
    }

    #[test]
    fn template_matches_name_prefix() {
        let tmpl = make_template("vine_creeper", 10, 10);
        assert!(tmpl.matches_name("vine"));
        assert!(!tmpl.matches_name("snake"));
    }
}
