use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// DamageType
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DamageType {
    Physical,
    Toxic,
    Electric,
    Thermal,
    Coherence,
}

impl Default for DamageType {
    fn default() -> Self { DamageType::Physical }
}

// ---------------------------------------------------------------------------
// FoodChainTier
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FoodChainTier {
    Grazer,      // primary consumers, non-aggressive
    Scavenger,   // opportunistic, non-aggressive unless cornered
    Predator,    // aggressive hunters
    Apex,        // top of the food chain, aggressive
    Coherence,   // field-native, not on the food chain
}

impl Default for FoodChainTier {
    fn default() -> Self { FoodChainTier::Grazer }
}

// ---------------------------------------------------------------------------
// MobStats & StatRanges (unified 6 stats + coherence, shared with players)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StatRange {
    pub min: u8,
    pub max: u8,
}

impl StatRange {
    pub const fn new(min: u8, max: u8) -> Self { Self { min, max } }

    fn roll(self, rng: &mut impl rand::Rng) -> u8 {
        if self.max <= self.min { self.min } else { rng.gen_range(self.min..=self.max) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StatRanges {
    pub str: StatRange,
    pub dex: StatRange,
    pub con: StatRange,
    pub int: StatRange,
    pub wis: StatRange,
    pub cha: StatRange,
}

impl StatRanges {
    pub fn for_tier(tier: &FoodChainTier) -> Self {
        match tier {
            FoodChainTier::Grazer => StatRanges {
                str: StatRange::new(6, 10), dex: StatRange::new(9, 13), con: StatRange::new(8, 12),
                int: StatRange::new(2, 4),  wis: StatRange::new(6, 10), cha: StatRange::new(3, 6),
            },
            FoodChainTier::Scavenger => StatRanges {
                str: StatRange::new(7, 11), dex: StatRange::new(10, 14), con: StatRange::new(8, 12),
                int: StatRange::new(3, 6),  wis: StatRange::new(8, 12),  cha: StatRange::new(2, 5),
            },
            FoodChainTier::Predator => StatRanges {
                str: StatRange::new(11, 15), dex: StatRange::new(11, 15), con: StatRange::new(10, 14),
                int: StatRange::new(4, 7),   wis: StatRange::new(9, 13),  cha: StatRange::new(4, 8),
            },
            FoodChainTier::Apex => StatRanges {
                str: StatRange::new(15, 19), dex: StatRange::new(10, 14), con: StatRange::new(14, 18),
                int: StatRange::new(6, 9),   wis: StatRange::new(11, 15), cha: StatRange::new(9, 13),
            },
            FoodChainTier::Coherence => StatRanges {
                str: StatRange::new(10, 14), dex: StatRange::new(11, 15), con: StatRange::new(12, 16),
                int: StatRange::new(8, 13),  wis: StatRange::new(12, 17), cha: StatRange::new(10, 15),
            },
        }
    }
}

/// Rolled individual stats for a living creature, sharing the same 6-stat
/// meaning and modifier curve as players, plus its field `coherence` rating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MobStats {
    pub str:       u8,
    pub dex:       u8,
    pub con:       u8,
    pub int:       u8,
    pub wis:       u8,
    pub cha:       u8,
    #[serde(default)]
    pub coherence: u8,
}

impl Default for MobStats {
    fn default() -> Self {
        Self { str: 10, dex: 10, con: 10, int: 4, wis: 8, cha: 5, coherence: 0 }
    }
}

impl MobStats {
    /// Same modifier curve as players: `(score - 10) / 2` rounded down.
    pub fn modifier(score: u8) -> i32 {
        (i32::from(score) - 10).div_euclid(2)
    }

    /// Rolls individual stats from the template's ranges (or tier defaults),
    /// with a small chance for an individual to break out with `INT > 8`
    /// (doubled in dense coherence or for coherence-tier fauna).
    pub fn roll(template: &MonsterTemplate, zone_coherence: u8, rng: &mut impl rand::Rng) -> Self {
        let ranges = template.effective_stat_ranges();
        let mut int = ranges.int.roll(rng);
        let boost = zone_coherence >= 60 || matches!(template.food_chain_tier, FoodChainTier::Coherence);
        let sapient_chance = if boost { 0.02 } else { 0.01 };
        let clever_chance = if boost { 0.10 } else { 0.05 };
        if int < 15 && rng.gen_bool(sapient_chance) {
            int = rng.gen_range(15..=17);
        } else if int <= 8 && rng.gen_bool(clever_chance) {
            int = rng.gen_range(9..=12);
        }
        let coh_bonus = if matches!(template.food_chain_tier, FoodChainTier::Coherence) { 25 } else { 0 };
        Self {
            str: ranges.str.roll(rng),
            dex: ranges.dex.roll(rng),
            con: ranges.con.roll(rng),
            int,
            wis: ranges.wis.roll(rng),
            cha: ranges.cha.roll(rng),
            coherence: zone_coherence.saturating_add(coh_bonus).min(100),
        }
    }
}

// ---------------------------------------------------------------------------
// LifeStage & Lifecycle
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LifeStage {
    Juvenile,
    #[default]
    Adult,
    Elder,
}

impl LifeStage {
    pub fn label(self) -> &'static str {
        match self {
            LifeStage::Juvenile => "juvenile",
            LifeStage::Adult    => "adult",
            LifeStage::Elder    => "elder",
        }
    }

    pub fn hp_scale(self) -> f32 {
        match self {
            LifeStage::Juvenile => 0.4,
            LifeStage::Adult    => 1.0,
            LifeStage::Elder    => 0.8,
        }
    }

    /// Formats a creature's template `short` name with its life stage prefix.
    pub fn display_name(self, short: &str) -> String {
        match self {
            LifeStage::Adult => short.to_string(),
            LifeStage::Juvenile => {
                let rest = short.strip_prefix("a ").or_else(|| short.strip_prefix("an ")).unwrap_or(short);
                format!("a young {rest}")
            }
            LifeStage::Elder => {
                let rest = short.strip_prefix("a ").or_else(|| short.strip_prefix("an ")).unwrap_or(short);
                format!("an elder {rest}")
            }
        }
    }
}

/// Species lifecycle timings in in-game days (fast childhood, long adulthood).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Lifecycle {
    /// Age (game days) at which a Juvenile becomes an Adult.
    pub juvenile_days:      f64,
    /// Age (game days) at which an Adult becomes an Elder.
    pub adult_days:         f64,
    /// Age (game days) at which an Elder dies of old age.
    pub lifespan_days:      f64,
    /// Cooldown (game days) before an adult can mate again.
    pub mate_cooldown_days: f64,
    #[serde(default = "one_u8")]
    pub litter_min:         u8,
    #[serde(default = "one_u8")]
    pub litter_max:         u8,
}

fn one_u8() -> u8 { 1 }

impl Lifecycle {
    pub fn for_tier(tier: &FoodChainTier) -> Self {
        match tier {
            FoodChainTier::Grazer => Lifecycle {
                juvenile_days: 2.0, adult_days: 20.0, lifespan_days: 25.0,
                mate_cooldown_days: 2.0, litter_min: 1, litter_max: 2,
            },
            FoodChainTier::Scavenger => Lifecycle {
                juvenile_days: 2.0, adult_days: 22.0, lifespan_days: 28.0,
                mate_cooldown_days: 3.0, litter_min: 1, litter_max: 2,
            },
            FoodChainTier::Predator => Lifecycle {
                juvenile_days: 3.0, adult_days: 30.0, lifespan_days: 40.0,
                mate_cooldown_days: 4.0, litter_min: 1, litter_max: 2,
            },
            FoodChainTier::Apex => Lifecycle {
                juvenile_days: 5.0, adult_days: 50.0, lifespan_days: 65.0,
                mate_cooldown_days: 8.0, litter_min: 1, litter_max: 1,
            },
            FoodChainTier::Coherence => Lifecycle {
                juvenile_days: 4.0, adult_days: 45.0, lifespan_days: 60.0,
                mate_cooldown_days: 6.0, litter_min: 1, litter_max: 1,
            },
        }
    }

    pub fn stage_for_age(&self, age_days: f64) -> LifeStage {
        if age_days < self.juvenile_days {
            LifeStage::Juvenile
        } else if age_days < self.adult_days {
            LifeStage::Adult
        } else {
            LifeStage::Elder
        }
    }
}

// ---------------------------------------------------------------------------
// LootEntry
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LootEntry {
    pub template_id: String,
    /// 0–100 probability this entry drops.
    pub chance:  u8,
    #[serde(default = "one")]
    pub qty_min: u32,
    #[serde(default = "one")]
    pub qty_max: u32,
}

fn one() -> u32 { 1 }

// ---------------------------------------------------------------------------
// CombatStats
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CombatStats {
    pub attack:     u32,
    pub defense:    u32,
    pub damage_min: u32,
    pub damage_max: u32,
    #[serde(default)]
    pub attack_type: DamageType,
    pub xp_value:   u32,
    #[serde(default)]
    pub resistances: Vec<DamageType>,
    #[serde(default)]
    pub immunities:  Vec<DamageType>,
}

// ---------------------------------------------------------------------------
// MonsterTemplate
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MonsterTemplate {
    pub id:          String,
    /// Match names used for targeting — first is canonical.
    pub names:       Vec<String>,
    /// Short form shown in inventory / combat messages.
    pub short:       String,
    /// Full text shown on `examine <mob>`.
    pub description: String,
    /// One-liner shown when the mob is present in a room or area.
    pub room_look:   String,
    pub health_min:  u32,
    pub health_max:  u32,
    pub combat:      CombatStats,

    // --- Behaviour flags ---
    /// Cannot move — plants, sessile alien organisms.
    #[serde(default)]
    pub stationary:         bool,
    /// Moves between adjacent areas/rooms on tick.
    #[serde(default)]
    pub wanders:            bool,
    /// Attacks players on sight.
    #[serde(default)]
    pub aggressive:         bool,
    /// Pursues fleeing players across locations.
    #[serde(default)]
    pub follows_aggressive: bool,
    /// Alerts same-template mobs in the same location when attacked.
    #[serde(default)]
    pub calls_for_help:     bool,
    /// How many locations away the mob detects players (1 = current only).
    #[serde(default = "default_detection_range")]
    pub detection_range:    u8,
    /// HP% at which this mob tries to flee. 0 = never flees.
    #[serde(default)]
    pub flee_threshold:     u8,

    // --- World state ---
    #[serde(default)]
    pub faction:        Option<String>,
    /// Seconds before respawning at spawn point. 0 = no respawn.
    #[serde(default)]
    pub respawn_secs:   u32,

    // --- Loot ---
    /// 0–100 chance any loot drops on death.
    #[serde(default)]
    pub chance_of_loot: u8,
    #[serde(default)]
    pub loot_table:     Vec<LootEntry>,

    /// Position in the food chain — drives spawn probability and AI behaviour.
    #[serde(default)]
    pub food_chain_tier: FoodChainTier,
    /// True if this template was procedurally generated at runtime.
    #[serde(default)]
    pub generated: bool,
    /// Object ids it wears and wields, put on when it spawns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equipment: Vec<crate::mob::player::Gear>,
    /// Skills this creature can teach for Insight (`learn`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teaches: Option<crate::skills::Teaches>,
    /// Optional lifecycle override; defaults to `Lifecycle::for_tier`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<Lifecycle>,
    /// Optional 6-stat ranges override; defaults to `StatRanges::for_tier`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stat_ranges: Option<StatRanges>,
}

fn default_detection_range() -> u8 { 1 }

impl MonsterTemplate {
    pub fn matches_name(&self, input: &str) -> bool {
        crate::names::name_matches(input, &self.names, &self.short)
    }

    pub fn effective_lifecycle(&self) -> Lifecycle {
        self.lifecycle.clone().unwrap_or_else(|| Lifecycle::for_tier(&self.food_chain_tier))
    }

    pub fn effective_stat_ranges(&self) -> StatRanges {
        self.stat_ranges.clone().unwrap_or_else(|| StatRanges::for_tier(&self.food_chain_tier))
    }
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

pub type MobRegistry = HashMap<String, MonsterTemplate>;
