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
}

fn default_detection_range() -> u8 { 1 }

impl MonsterTemplate {
    pub fn matches_name(&self, input: &str) -> bool {
        crate::names::name_matches(input, &self.names, &self.short)
    }

    pub fn effective_lifecycle(&self) -> Lifecycle {
        self.lifecycle.clone().unwrap_or_else(|| Lifecycle::for_tier(&self.food_chain_tier))
    }
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

pub type MobRegistry = HashMap<String, MonsterTemplate>;
