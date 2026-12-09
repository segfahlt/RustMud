//! Skills: the list, ranks, each character's values and directions, and the
//! total cap. Every skill and number comes from `data/world/skills.json`; the
//! design is `design/skills.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::stats::{Ability, Trend};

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

    pub fn set_value(&mut self, id: &str, value: Tenths) {
        let trend = self.trend(id);
        self.0.insert(id.to_string(), SkillEntry { value: value.min(Tenths::MAX), trend });
    }

    /// Whether the player has touched the skill: trained it, or set its direction.
    pub fn has(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    /// Drops skills `known` rejects, returning their ids.
    pub fn retain_known(&mut self, known: impl Fn(&str) -> bool) -> Vec<String> {
        let gone: Vec<String> = self.0.keys().filter(|id| !known(id)).cloned().collect();
        for id in &gone {
            self.0.remove(id);
        }
        gone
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
            for r in &s.related {
                if !seen.contains(r.as_str()) {
                    errors.push(format!("skill '{}' names unknown related skill '{r}'", s.id));
                }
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

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Five skills in two groups and two eras, with starting skills for the
    /// two professions the creation tests use.
    pub(crate) fn config() -> SkillsConfig {
        serde_json::from_value(serde_json::json!({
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
        cfg.skills[4].related = vec!["juggling".into()];
        cfg.professions.get_mut("trade").unwrap().insert("dancing".into(), 120);
        cfg.cap = 30;
        cfg.skills[0].name = "Firearms".into();
        cfg.skills[2].name = "Combat".into();
        let errors = cfg.validate(&["military", "trade", "medical"], &STAGES);
        for want in ["unknown group 'magic'", "one or two stats", "stage 'cosmic'", "related skill 'juggling'",
                     "unknown skill 'dancing'", "dancing above 100", "above the cap of 30",
                     "'medical' has no starting skills", "name 'Firearms' is used twice",
                     "'fabrication' has the name of a group"] {
            assert!(errors.iter().any(|e| e.contains(want)), "{want}: {errors:?}");
        }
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
