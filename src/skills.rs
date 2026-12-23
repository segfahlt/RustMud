//! Skills: the list, ranks, each character's values and directions, and the
//! total cap. Every skill and number comes from `data/world/skills.json`; the
//! design is `design/skills.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::stats::{Ability, Trend};

/// Shared data block for world teachers (NPCs, objects, creatures):
/// `"teaches": {"skills": {"medicine": 60}, "needs": {"attunement": "developed"}}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Teaches {
    pub skills: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<TeacherNeeds>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TeacherNeeds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attunement: Option<String>,
}

/// A skill value in tenths (0 to 1000), so gains of 0.1 add up exactly.
/// Saved as a number with one decimal: 30.0, 12.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Tenths(pub u16);

impl Tenths {
    pub const MAX: Tenths = Tenths(1000);

    pub fn from_points(points: f64) -> Tenths {
        Tenths((points * 10.0).round().clamp(0.0, 1000.0) as u16)
    }

    pub fn points(self) -> f64 {
        f64::from(self.0) / 10.0
    }
}

impl std::fmt::Display for Tenths {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = format!("{}.{}", self.0 / 10, self.0 % 10);
        f.pad(&text)
    }
}

impl Serialize for Tenths {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f64(self.points())
    }
}

impl<'de> Deserialize<'de> for Tenths {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Tenths::from_points(f64::deserialize(d)?))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillEntry {
    pub value: Tenths,
    #[serde(default, skip_serializing_if = "is_raise")]
    pub trend: Trend,
}

fn is_raise(t: &Trend) -> bool {
    *t == Trend::Raise
}

/// A character's skills by id. Skills never touched are absent and count as 0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CharacterSkills(BTreeMap<String, SkillEntry>);

impl CharacterSkills {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// A skill at 0 that is set to rise is the same as one never touched, so
    /// it leaves no entry, as with `set_trend`.
    pub fn set_value(&mut self, id: &str, value: Tenths) {
        let trend = self.trend(id);
        if value == Tenths(0) && trend == Trend::Raise {
            self.0.remove(id);
            return;
        }
        self.0.insert(id.to_string(), SkillEntry { value: value.min(Tenths::MAX), trend });
    }

    /// Whether the player has touched the skill: trained it, or set its direction.
    pub fn has(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    /// Takes out the skills `known` rejects and returns them.
    pub fn split_unknown(&mut self, known: impl Fn(&str) -> bool) -> CharacterSkills {
        let (kept, unknown) = std::mem::take(&mut self.0).into_iter().partition(|(id, _)| known(id));
        self.0 = kept;
        CharacterSkills(unknown)
    }

    /// These skills with `other`'s added; on a shared id, these win.
    pub fn with(&self, other: &CharacterSkills) -> CharacterSkills {
        let mut all = other.0.clone();
        all.extend(self.0.clone());
        CharacterSkills(all)
    }

    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }

    pub fn value(&self, id: &str) -> Tenths {
        self.0.get(id).map_or(Tenths(0), |e| e.value)
    }

    pub fn trend(&self, id: &str) -> Trend {
        self.0.get(id).map_or(Trend::Raise, |e| e.trend)
    }

    pub fn set_trend(&mut self, id: &str, trend: Trend) {
        let entry = self.0.entry(id.to_string()).or_insert(SkillEntry { value: Tenths(0), trend: Trend::Raise });
        entry.trend = trend;
        if entry.value == Tenths(0) && trend == Trend::Raise {
            self.0.remove(id);
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = (&String, &SkillEntry)> {
        self.0.iter()
    }

    /// The sum of every value, in tenths.
    pub fn total(&self) -> u32 {
        self.0.values().map(|e| u32::from(e.value.0)).sum()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rank {
    pub name: String,
    pub min:  f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    pub id:   String,
    pub name: String,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct SkillDef {
    pub id:          String,
    pub name:        String,
    pub era:         String,
    pub group:       String,
    /// The stat or two that govern the skill.
    pub stats:       Vec<Ability>,
    pub description: String,
    #[serde(default)]
    pub crafting:    bool,
    /// False for skills that cannot be attempted at all without training.
    #[serde(default = "yes")]
    pub untrained:   bool,
    /// The Attunement stage the skill needs, by name from `stats.json`.
    #[serde(default)]
    pub attunement:  Option<String>,
    /// Skills whose training speeds gains in this one.
    #[serde(default)]
    pub related:     Vec<String>,
}

/// How a check is rolled: the chance of success in percent is
/// `base + (skill - difficulty) + per_modifier × stat modifier`, kept between
/// `min` and `max`.
#[derive(Debug, Clone, Deserialize)]
pub struct CheckRules {
    pub base:         i32,
    pub per_modifier: i32,
    pub min:          i32,
    pub max:          i32,
    /// Perception difficulty of `search` for a hidden object.
    pub search:       f64,
    /// Real seconds before a character may search the same place again.
    pub search_cooldown_secs: u64,
}

/// When a use of a skill may raise it, and by how much the chance falls as
/// the skill rises. The design is "How skills are learned" in `design/skills.md`.
#[derive(Debug, Clone, Deserialize)]
pub struct GainRules {
    /// The chance of a gain at 0: `chance × (1 - value / scale)`.
    pub chance:           f64,
    pub scale:            f64,
    /// No gain from a task this far or more below the skill, in points.
    pub challenge_margin: f64,
    /// At most one gain per skill in this many real seconds.
    pub cooldown_secs:    u64,
    /// Each related skill at `related_min` or more multiplies the chance by
    /// one more `related_bonus`, up to `related_max`.
    pub related_min:      f64,
    pub related_bonus:    f64,
    pub related_max:      f64,
}

/// How hard moving outdoors and studying creatures are, in skill points.
#[derive(Debug, Clone, Deserialize)]
pub struct Exertion {
    /// By traffic stage, from `pristine` to `road`: fresh ground is harder.
    pub stages:               HashMap<String, f64>,
    /// Navigation adds this times the zone's coherence density (0 to 100).
    pub navigation_coherence: f64,
    /// Xenobiology, by the creature's food-chain tier.
    pub creatures:            HashMap<String, f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Training {
    pub check:    CheckRules,
    pub gain:     GainRules,
    pub exertion: Exertion,
    pub study:    StudyRules,
    pub teaching: TeachingRules,
}

/// A teacher beside a student multiplies the student's gain chance.
#[derive(Debug, Clone, Deserialize)]
pub struct TeachingRules {
    pub multiplier:    f64,
    /// Teaching helps only up to this many points below the teacher.
    pub below_teacher: u16,
    /// The most points teaching can add to one skill in a real day.
    pub daily_points:  f64,
}

impl TeachingRules {
    pub fn daily_tenths(&self) -> u16 {
        (self.daily_points * 10.0).round() as u16
    }
}

/// Study turns Insight, earned by playing, into skill at once. The design is
/// "Study" in `design/skills.md`.
#[derive(Debug, Clone, Deserialize)]
pub struct StudyRules {
    /// Active minutes (a minute in which the player typed a command) per Insight.
    pub minutes_per_insight: u32,
    /// The most Insight a character can hold.
    pub insight_cap:         u32,
    /// Study takes no skill past this many points.
    pub ceiling:             u16,
    /// Insight per 0.1 point from a data chip, and from the archive.
    pub specialist_cost:     u32,
    pub general_cost:        u32,
    /// Skill groups the archive cannot teach: what a body or the field must learn itself.
    pub archive_excludes:    Vec<String>,
}

impl Default for Training {
    fn default() -> Self {
        Training {
            check: CheckRules { base: 50, per_modifier: 5, min: 5, max: 95, search: 20.0, search_cooldown_secs: 60 },
            gain:  GainRules {
                chance: 0.25, scale: 120.0, challenge_margin: 25.0, cooldown_secs: 30,
                related_min: 40.0, related_bonus: 0.25, related_max: 2.0,
            },
            exertion: Exertion { stages: HashMap::new(), navigation_coherence: 0.0, creatures: HashMap::new() },
            study: StudyRules {
                minutes_per_insight: 4, insight_cap: 100, ceiling: 30, specialist_cost: 1, general_cost: 2,
                archive_excludes: vec![],
            },
            teaching: TeachingRules { multiplier: 3.0, below_teacher: 30, daily_points: 1.0 },
        }
    }
}

/// Insight held for study, and the active minutes counted toward the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyBank {
    pub insight: u32,
    #[serde(default)]
    pub minutes: u32,
}

impl StudyBank {
    pub fn is_empty(&self) -> bool {
        *self == StudyBank::default()
    }

    /// Counts one active minute. Nothing builds up while the bank is full.
    pub fn active_minute(&mut self, rules: &StudyRules) {
        if self.insight >= rules.insight_cap {
            return;
        }
        self.minutes += 1;
        if self.minutes >= rules.minutes_per_insight {
            self.minutes = 0;
            self.insight += 1;
        }
    }
}

/// The skill that adds to hit points and stamina.
pub const CONDITIONING: &str = "conditioning";

pub const TRAFFIC_STAGES: [&str; 6] = ["pristine", "marked", "path", "footpath", "trail", "road"];
pub const TIERS: [&str; 5] = ["grazer", "scavenger", "predator", "apex", "coherence"];

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SkillsConfig {
    /// The most skill points a character can hold in total.
    pub cap:         u32,
    pub ranks:       Vec<Rank>,
    pub groups:      Vec<Named>,
    pub eras:        Vec<Named>,
    /// Starting skills and their values, by profession id.
    pub professions: HashMap<String, BTreeMap<String, u16>>,
    pub skills:      Vec<SkillDef>,
    pub training:    Training,
}

/// What a typed skill name matched.
#[derive(Debug)]
pub enum Found<'a> {
    One(&'a SkillDef),
    Several(Vec<&'a SkillDef>),
    None,
}

impl SkillsConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Everything wrong with the settings, checked against the professions in
    /// `creation.json` and the Attunement stages in `stats.json`.
    pub fn validate(&self, profession_ids: &[&str], stages: &[&str]) -> Vec<String> {
        let mut errors = Vec::new();
        let group_ids: HashSet<&str> = self.groups.iter().map(|g| g.id.as_str()).collect();
        let era_ids: HashSet<&str> = self.eras.iter().map(|e| e.id.as_str()).collect();
        let mut seen = HashSet::new();
        let mut names = HashSet::new();
        let reserved: HashSet<String> = self.groups.iter().chain(&self.eras)
            .flat_map(|n| [n.id.to_lowercase(), n.name.to_lowercase()])
            .chain(["all".to_string()])
            .collect();
        for s in &self.skills {
            if !seen.insert(s.id.as_str()) {
                errors.push(format!("skill '{}' is listed twice", s.id));
            }
            if !names.insert(s.name.to_lowercase()) {
                errors.push(format!("skill name '{}' is used twice", s.name));
            }
            if reserved.contains(&s.name.to_lowercase()) || reserved.contains(&s.id) {
                errors.push(format!("skill '{}' has the name of a group, an era, or 'all'", s.id));
            }
            if !group_ids.contains(s.group.as_str()) {
                errors.push(format!("skill '{}' has unknown group '{}'", s.id, s.group));
            }
            if !era_ids.contains(s.era.as_str()) {
                errors.push(format!("skill '{}' has unknown era '{}'", s.id, s.era));
            }
            if !(1..=2).contains(&s.stats.len()) {
                errors.push(format!("skill '{}' must name one or two stats", s.id));
            }
            if let Some(stage) = &s.attunement
                && !stages.contains(&stage.as_str()) {
                errors.push(format!("skill '{}' needs unknown Attunement stage '{stage}'", s.id));
            }
        }
        for s in &self.skills {
            let mut listed = HashSet::new();
            for r in &s.related {
                if !listed.insert(r.as_str()) {
                    errors.push(format!("skill '{}' lists related skill '{r}' twice", s.id));
                }
                if !seen.contains(r.as_str()) {
                    errors.push(format!("skill '{}' names unknown related skill '{r}'", s.id));
                }
                if *r == s.id {
                    errors.push(format!("skill '{}' names itself as related", s.id));
                }
            }
        }
        errors.extend(self.training.problems());
        for g in &self.training.study.archive_excludes {
            if !group_ids.contains(g.as_str()) {
                errors.push(format!("training.study.archive_excludes names unknown group '{g}'"));
            }
        }
        for id in ["conditioning", "navigation", "medicine", "xenobiology"] {
            if !seen.contains(id) {
                errors.push(format!("skill '{id}' is trained by the game but is not in the list"));
            }
        }
        let mut last = -1.0;
        for r in &self.ranks {
            if r.min <= last {
                errors.push(format!("rank '{}' does not start above the one before it", r.name));
            }
            last = r.min;
        }
        if self.ranks.first().is_none_or(|r| r.min != 0.0) {
            errors.push("the first rank must start at 0".to_string());
        }
        for id in profession_ids {
            if !self.professions.contains_key(*id) {
                errors.push(format!("profession '{id}' has no starting skills"));
            }
        }
        let mut profs: Vec<&String> = self.professions.keys().collect();
        profs.sort();
        for id in profs {
            if !profession_ids.contains(&id.as_str()) {
                errors.push(format!("starting skills for '{id}', which is not a profession in creation.json"));
            }
            let start = &self.professions[id];
            for (skill, &value) in start {
                if !seen.contains(skill.as_str()) {
                    errors.push(format!("profession '{id}' starts with unknown skill '{skill}'"));
                }
                if value > 100 {
                    errors.push(format!("profession '{id}' starts {skill} above 100"));
                }
            }
            let total: u32 = start.values().map(|&v| u32::from(v)).sum();
            if total > self.cap {
                errors.push(format!("profession '{id}' starts with {total} points, above the cap of {}", self.cap));
            }
        }
        errors
    }

    /// Treatments that could never work: an unknown skill, or an item that is
    /// not a healing consumable.
    pub fn treatment_problems(&self, registry: &crate::world::ObjectRegistry) -> Vec<String> {
        let mut errors: Vec<String> = registry.values()
            .filter_map(|t| t.treatment.as_ref().map(|tr| (t, tr)))
            .flat_map(|(t, tr)| {
                let mut found = Vec::new();
                if self.skill(&tr.skill).is_none() {
                    found.push(format!("object '{}' is a treatment with unknown skill '{}'", t.id, tr.skill));
                }
                if !matches!(t.category, crate::world::object::ObjectCategory::Consumable) || t.health_restore == 0 {
                    found.push(format!("object '{}' has a treatment but is not a consumable that restores health", t.id));
                }
                found
            })
            .collect();
        errors.sort();
        errors
    }

    /// Data chips that name unknown skills, or skills no source can teach:
    /// field skills, and the groups the archive leaves out (the body's).
    pub fn study_problems(&self, registry: &crate::world::ObjectRegistry) -> Vec<String> {
        let mut errors = Vec::new();
        for t in registry.values() {
            let Some(crate::world::object::StudyUse::Teaches(ids)) = &t.study else { continue };
            if ids.is_empty() {
                errors.push(format!("object '{}' teaches nothing", t.id));
            }
            for id in ids {
                match self.skill(id) {
                    None => errors.push(format!("object '{}' teaches unknown skill '{id}'", t.id)),
                    Some(def) if def.attunement.is_some() =>
                        errors.push(format!("object '{}' teaches {}, which needs Attunement, not study", t.id, def.name)),
                    Some(def) if self.training.study.archive_excludes.contains(&def.group) =>
                        errors.push(format!("object '{}' teaches {}, which only doing can teach", t.id, def.name)),
                    Some(_) => {}
                }
            }
        }
        errors.sort();
        errors
    }

    /// World teachers (NPCs, objects, creatures) with empty skill lists,
    /// unknown skills, values outside 1..=100, or unknown attunement stages.
    pub fn teaches_problems(&self, world: &crate::world::World, attunement_stages: &[&str]) -> Vec<String> {
        let mut errors = Vec::new();
        let mut check = |who: String, t: &Teaches| {
            if t.skills.is_empty() {
                errors.push(format!("{who}: teaches has no skills"));
            }
            if let Some(stage) = t.needs.as_ref().and_then(|n| n.attunement.as_deref())
                && !attunement_stages.contains(&stage)
            {
                errors.push(format!("{who}: teaches needs unknown attunement stage '{stage}'"));
            }
            for (skill_id, &val) in &t.skills {
                if self.skill(skill_id).is_none() {
                    errors.push(format!("{who}: teaches unknown skill '{skill_id}'"));
                }
                if val == 0 || val > 100 {
                    errors.push(format!("{who}: teaches '{skill_id}' value {val} must be 1..=100"));
                }
            }
        };
        for npc in world.npc_templates.values() {
            if let Some(t) = &npc.teaches {
                check(format!("npc '{}'", npc.id), t);
            }
        }
        for obj in world.object_registry.values() {
            if let Some(t) = &obj.teaches {
                check(format!("object '{}'", obj.id), t);
            }
        }
        for mob in world.mob_registry.values() {
            if let Some(t) = &mob.teaches {
                check(format!("mob '{}'", mob.id), t);
            }
        }
        errors.sort();
        errors
    }

    pub fn skill(&self, id: &str) -> Option<&SkillDef> {
        self.skills.iter().find(|s| s.id == id)
    }

    /// A skill by its full name or id, then by the start of its name, then by
    /// the start of any word in it ("equip" finds Heavy Equipment).
    pub fn find(&self, typed: &str) -> Found<'_> {
        let typed = typed.trim().to_lowercase();
        if typed.is_empty() {
            return Found::None;
        }
        let tiers: [&dyn Fn(&SkillDef) -> bool; 3] = [
            &|s| s.name.to_lowercase() == typed || s.id == typed,
            &|s| s.name.to_lowercase().starts_with(&typed),
            &|s| s.name.to_lowercase().split_whitespace().any(|w| w.starts_with(&typed)),
        ];
        for tier in tiers {
            let hits: Vec<&SkillDef> = self.skills.iter().filter(|s| tier(s)).collect();
            match hits.len() {
                0 => continue,
                1 => return Found::One(hits[0]),
                _ => return Found::Several(hits),
            }
        }
        Found::None
    }

    pub fn rank(&self, value: Tenths) -> &str {
        self.ranks.iter().rev()
            .find(|r| value.points() >= r.min)
            .map_or("", |r| r.name.as_str())
    }

    /// A profession's starting skills; empty for an unknown or missing profession.
    pub fn starting(&self, profession: Option<&str>) -> CharacterSkills {
        let Some(start) = profession.and_then(|id| self.professions.get(id)) else {
            return CharacterSkills::default();
        };
        CharacterSkills(start.iter()
            .map(|(id, &v)| (id.clone(), SkillEntry { value: Tenths(v.saturating_mul(10)), trend: Trend::Raise }))
            .collect())
    }
}

impl Training {
    fn problems(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let (c, g, e) = (&self.check, &self.gain, &self.exertion);
        if !(0 <= c.min && c.min <= c.max && c.max <= 100) {
            errors.push("training.check: min and max must be percents with min no higher than max".to_string());
        }
        if !(g.chance > 0.0 && g.chance <= 1.0) {
            errors.push("training.gain.chance must be above 0 and at most 1".to_string());
        }
        if g.scale <= 100.0 {
            errors.push("training.gain.scale must be above 100, or skills near 100 never gain".to_string());
        }
        if g.challenge_margin < 0.0 || g.related_bonus < 0.0 || g.related_max < 1.0 {
            errors.push("training.gain: challenge_margin and related_bonus cannot be negative, nor related_max below 1".to_string());
        }
        let st = &self.study;
        if st.minutes_per_insight == 0 || st.insight_cap == 0 || st.specialist_cost == 0 || st.general_cost == 0 {
            errors.push("training.study: minutes_per_insight, insight_cap and the costs must be above 0".to_string());
        }
        let t = &self.teaching;
        if t.multiplier < 1.0 || !(1..=1000).contains(&t.daily_tenths()) || t.below_teacher > 100 {
            errors.push("training.teaching: multiplier at least 1, daily_points 0.1 to 100, below_teacher at most 100".to_string());
        }
        if st.ceiling == 0 || st.ceiling > 100 {
            errors.push("training.study.ceiling must be from 1 to 100".to_string());
        }
        for (what, map, keys) in [("stages", &e.stages, &TRAFFIC_STAGES[..]), ("creatures", &e.creatures, &TIERS[..])] {
            for k in keys {
                if !map.contains_key(*k) {
                    errors.push(format!("training.exertion.{what} has no '{k}'"));
                }
            }
            let mut extra: Vec<&String> = map.keys().filter(|k| !keys.contains(&k.as_str())).collect();
            extra.sort();
            for k in extra {
                errors.push(format!("training.exertion.{what} has unknown '{k}'"));
            }
        }
        errors
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Five skills in two groups and two eras, with starting skills for the
    /// two professions the creation tests use.
    pub(crate) fn config() -> SkillsConfig {
        let shipped: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string("data/world/skills.json").unwrap()).unwrap();
        serde_json::from_value(serde_json::json!({
            "training": shipped["training"],
            "cap": 700,
            "ranks": [{"name": "Untrained", "min": 0}, {"name": "Novice", "min": 0.1},
                      {"name": "Competent", "min": 20}, {"name": "Skilled", "min": 40},
                      {"name": "Expert", "min": 60}, {"name": "Master", "min": 80},
                      {"name": "Legendary", "min": 95}],
            "groups": [{"id": "combat", "name": "Combat"}, {"id": "technical", "name": "Technical"}],
            "eras": [{"id": "survival", "name": "Survival"}, {"id": "industry", "name": "Industry and power"}],
            "professions": {
                "military": {"firearms": 30, "melee": 20},
                "trade": {"heavy_equipment": 20}
            },
            "skills": [
                {"id": "melee", "name": "Melee", "era": "survival", "group": "combat",
                 "stats": ["str", "dex"], "description": "Knives and batons"},
                {"id": "firearms", "name": "Firearms", "era": "survival", "group": "combat",
                 "stats": ["dex"], "description": "Earth guns"},
                {"id": "fabrication", "name": "Fabrication", "era": "survival", "group": "technical",
                 "stats": ["int", "str"], "description": "Metal goods", "crafting": true},
                {"id": "field_sense", "name": "Field Sense", "era": "survival", "group": "technical",
                 "stats": ["wis"], "description": "Reading the field", "attunement": "early"},
                {"id": "heavy_equipment", "name": "Heavy Equipment", "era": "industry", "group": "technical",
                 "stats": ["dex", "con"], "description": "Industrial machines", "related": ["fabrication"]}
            ]
        })).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::test_support::config;

    const STAGES: [&str; 4] = ["unattuned", "early", "developed", "high"];

    #[test]
    fn shipped_skills_are_valid_against_the_shipped_professions() {
        let creation = crate::creation::CreationConfig::load(Path::new("data/world/creation.json")).unwrap();
        let ids: Vec<&str> = creation.professions.iter().map(|p| p.id.as_str()).collect();
        let cfg = SkillsConfig::load(Path::new("data/world/skills.json")).unwrap();
        assert_eq!(cfg.validate(&ids, &STAGES), Vec::<String>::new());
        assert_eq!(cfg.skills.len(), 58);
        for s in &cfg.skills {
            assert!((2..=3).contains(&s.related.len()), "{} lists two or three related skills", s.id);
        }
        for (id, start) in &cfg.professions {
            let mut values: Vec<u16> = start.values().copied().collect();
            values.sort();
            assert_eq!(values, [20, 20, 30, 30], "{id}");
        }
        for p in &creation.professions {
            let mut start: Vec<(&str, u16)> = cfg.professions[&p.id].iter()
                .map(|(id, &v)| (cfg.skill(id).unwrap().name.as_str(), v))
                .collect();
            start.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let text: Vec<String> = start.iter().map(|(n, v)| format!("{n} {v}")).collect();
            assert_eq!(p.skills, text.join(", "), "creation.json shows {}'s starting skills", p.id);
        }
    }

    #[test]
    fn validate_reports_problems() {
        let mut cfg = config();
        cfg.skills[1].group = "magic".into();
        cfg.skills[2].stats.clear();
        cfg.skills[3].attunement = Some("cosmic".into());
        cfg.skills[4].related = vec!["juggling".into(), cfg.skills[4].id.clone(), "melee".into(), "melee".into()];
        cfg.professions.get_mut("trade").unwrap().insert("dancing".into(), 120);
        cfg.cap = 30;
        cfg.skills[0].name = "Firearms".into();
        cfg.skills[2].name = "Combat".into();
        let errors = cfg.validate(&["military", "trade", "medical"], &STAGES);
        for want in ["unknown group 'magic'", "one or two stats", "stage 'cosmic'", "related skill 'juggling'", "names itself as related", "related skill 'melee' twice",
                     "unknown skill 'dancing'", "dancing above 100", "above the cap of 30",
                     "'medical' has no starting skills", "name 'Firearms' is used twice",
                     "'fabrication' has the name of a group"] {
            assert!(errors.iter().any(|e| e.contains(want)), "{want}: {errors:?}");
        }
    }

    #[test]
    fn validate_reports_training_problems() {
        let mut cfg = SkillsConfig::load(Path::new("data/world/skills.json")).unwrap();
        cfg.training.gain.chance = 1.5;
        cfg.training.gain.scale = 100.0;
        cfg.training.check.min = 96;
        cfg.training.exertion.stages.remove("road");
        cfg.training.exertion.creatures.insert("dragon".into(), 90.0);
        cfg.training.teaching.daily_points = 0.04;
        cfg.skills.retain(|s| s.id != "navigation");
        cfg.skills.iter_mut().for_each(|s| s.related.retain(|r| r != "navigation"));
        let errors = cfg.training.problems();
        for want in ["gain.chance", "gain.scale", "check: min and max", "stages has no 'road'", "unknown 'dragon'", "daily_points 0.1"] {
            assert!(errors.iter().any(|e| e.contains(want)), "{want}: {errors:?}");
        }
        assert!(cfg.validate(&[], &STAGES).iter().any(|e| e.contains("'navigation' is trained by the game")));
    }

    #[test]
    fn treatments_must_name_a_skill_and_heal() {
        let world = crate::world::loader::load_world(Path::new("data")).unwrap();
        let cfg = SkillsConfig::load(Path::new("data/world/skills.json")).unwrap();
        assert_eq!(cfg.treatment_problems(&world.object_registry), Vec::<String>::new(), "the shipped items");
        let mut registry = crate::world::ObjectRegistry::new();
        let mut kit = world.object_registry["medical_kit"].clone();
        kit.treatment.as_mut().unwrap().skill = "juggling".into();
        registry.insert(kit.id.clone(), kit.clone());
        kit.id = "inert_kit".into();
        kit.health_restore = 0;
        kit.treatment.as_mut().unwrap().skill = "medicine".into();
        registry.insert(kit.id.clone(), kit);
        assert_eq!(cfg.treatment_problems(&registry), [
            "object 'inert_kit' has a treatment but is not a consumable that restores health",
            "object 'medical_kit' is a treatment with unknown skill 'juggling'",
        ]);
    }

    #[test]
    fn study_sources_must_teach_known_skills_without_attunement() {
        let world = crate::world::loader::load_world(Path::new("data")).unwrap();
        let cfg = SkillsConfig::load(Path::new("data/world/skills.json")).unwrap();
        assert_eq!(cfg.study_problems(&world.object_registry), Vec::<String>::new(), "the shipped items");
        use crate::world::object::StudyUse;
        let mut registry = crate::world::ObjectRegistry::new();
        let mut chip = world.object_registry["medical_data_chip"].clone();
        chip.study = Some(StudyUse::Teaches(vec!["juggling".into(), "psionics".into(), "conditioning".into()]));
        registry.insert(chip.id.clone(), chip.clone());
        chip.id = "empty_chip".into();
        chip.study = Some(StudyUse::Teaches(vec![]));
        registry.insert(chip.id.clone(), chip);
        assert_eq!(cfg.study_problems(&registry), [
            "object 'empty_chip' teaches nothing",
            "object 'medical_data_chip' teaches Conditioning, which only doing can teach",
            "object 'medical_data_chip' teaches Psionics, which needs Attunement, not study",
            "object 'medical_data_chip' teaches unknown skill 'juggling'",
        ]);
    }

    #[test]
    fn find_by_name_prefix_or_word() {
        let cfg = config();
        let name = |f: Found| match f { Found::One(s) => s.id.clone(), other => format!("{other:?}") };
        assert_eq!(name(cfg.find("Firearms")), "firearms");
        assert_eq!(name(cfg.find("fab")), "fabrication");
        assert_eq!(name(cfg.find("heavy_equipment")), "heavy_equipment");
        assert_eq!(name(cfg.find("equip")), "heavy_equipment", "a word inside the name");
        assert!(matches!(cfg.find("f"), Found::Several(v) if v.len() == 3));
        assert!(matches!(cfg.find("juggling"), Found::None));
    }

    #[test]
    fn ranks_by_value() {
        let cfg = config();
        assert_eq!([0, 1, 199, 200, 950, 1000].map(|t| cfg.rank(Tenths(t))),
                   ["Untrained", "Novice", "Novice", "Competent", "Legendary", "Legendary"]);
    }

    #[test]
    fn tenths_save_as_one_decimal_and_round_on_load() {
        let mut skills = CharacterSkills::default();
        skills.0.insert("melee".into(), SkillEntry { value: Tenths(125), trend: Trend::Raise });
        skills.set_trend("firearms", Trend::Lock);
        let json = serde_json::to_value(&skills).unwrap();
        assert_eq!(json, serde_json::json!({ "melee": { "value": 12.5 }, "firearms": { "value": 0.0, "trend": "lock" } }));
        let back: CharacterSkills = serde_json::from_value(serde_json::json!({ "melee": { "value": 12.34 } })).unwrap();
        assert_eq!(back.value("melee"), Tenths(123));
        assert_eq!(format!("{:>6}", Tenths(5)), "   0.5");
    }

    #[test]
    fn setting_an_untouched_skill_back_to_raise_forgets_it() {
        let mut skills = CharacterSkills::default();
        skills.set_trend("melee", Trend::Lock);
        skills.set_trend("melee", Trend::Raise);
        assert!(skills.0.is_empty());
    }

    #[test]
    fn starting_skills_follow_the_profession() {
        let cfg = config();
        let s = cfg.starting(Some("military"));
        assert_eq!((s.value("firearms"), s.value("melee"), s.total()), (Tenths(300), Tenths(200), 500));
        assert!(cfg.starting(None).0.is_empty());
    }
}
