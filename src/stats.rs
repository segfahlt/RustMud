//! Character stats: the six abilities, point-buy, vitals and the stats unique
//! to The Eye. Every number comes from `data/world/stats.json`; the design is
//! `design/player-stats.md`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::skills::Tenths;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ability {
    Str,
    Dex,
    Con,
    Int,
    Wis,
    Cha,
}

impl Ability {
    pub const ALL: [Ability; 6] = [Ability::Str, Ability::Dex, Ability::Con, Ability::Int, Ability::Wis, Ability::Cha];

    pub fn short(self) -> &'static str {
        match self {
            Ability::Str => "STR",
            Ability::Dex => "DEX",
            Ability::Con => "CON",
            Ability::Int => "INT",
            Ability::Wis => "WIS",
            Ability::Cha => "CHA",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Ability::Str => "Strength",
            Ability::Dex => "Dexterity",
            Ability::Con => "Constitution",
            Ability::Int => "Intelligence",
            Ability::Wis => "Wisdom",
            Ability::Cha => "Charisma",
        }
    }

    /// The short form ("str") or at least three letters of the name ("stren").
    pub fn parse(word: &str) -> Option<Ability> {
        let w = word.to_lowercase();
        Ability::ALL.into_iter().find(|a| {
            a.short().eq_ignore_ascii_case(&w) || (w.len() >= 3 && a.name().to_lowercase().starts_with(&w))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Abilities {
    pub str: u8,
    pub dex: u8,
    pub con: u8,
    pub int: u8,
    pub wis: u8,
    pub cha: u8,
}

impl Abilities {
    pub fn all(value: u8) -> Self {
        Abilities { str: value, dex: value, con: value, int: value, wis: value, cha: value }
    }

    pub fn get(&self, a: Ability) -> u8 {
        match a {
            Ability::Str => self.str,
            Ability::Dex => self.dex,
            Ability::Con => self.con,
            Ability::Int => self.int,
            Ability::Wis => self.wis,
            Ability::Cha => self.cha,
        }
    }

    pub fn set(&mut self, a: Ability, value: u8) {
        match a {
            Ability::Str => self.str = value,
            Ability::Dex => self.dex = value,
            Ability::Con => self.con = value,
            Ability::Int => self.int = value,
            Ability::Wis => self.wis = value,
            Ability::Cha => self.cha = value,
        }
    }

    pub fn total(&self) -> u32 {
        Ability::ALL.iter().map(|&a| u32::from(self.get(a))).sum()
    }
}

/// The D&D modifier: 10 gives +0, 14 gives +2, 8 and 9 give -1.
pub fn modifier(score: u8) -> i32 {
    (i32::from(score) - 10).div_euclid(2)
}

/// Whether a stat may grow, may give up points to others, or stays as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trend {
    #[default]
    Raise,
    Lower,
    Lock,
}

impl Trend {
    pub fn parse(word: &str) -> Option<Trend> {
        match word.to_lowercase().as_str() {
            "raise" => Some(Trend::Raise),
            "lower" => Some(Trend::Lower),
            "lock"  => Some(Trend::Lock),
            _       => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Trend::Raise => "raise",
            Trend::Lower => "lower",
            Trend::Lock  => "lock",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Trend::Raise => "▲",
            Trend::Lower => "▼",
            Trend::Lock  => "●",
        }
    }
}

/// A character's stats, saved with the character.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterStats {
    pub abilities:  Abilities,
    /// Only stats not set to raise are listed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trends:     BTreeMap<Ability, Trend>,
    pub stamina:    u32,
    #[serde(default)]
    pub attunement: f32,
    #[serde(default)]
    pub exposure:   f32,
    pub friction:   f32,
    pub composure:  f32,
    /// Hidden from the player.
    #[serde(default)]
    pub scrutiny:   f32,
    /// Set for characters made before stats existed, until they use `pointbuy`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub point_buy_pending: bool,
}

impl CharacterStats {
    pub fn new(abilities: Abilities, cfg: &StatsConfig, conditioning: Tenths) -> Self {
        CharacterStats {
            abilities,
            trends:     BTreeMap::new(),
            stamina:    cfg.max_stamina(&abilities, conditioning),
            attunement: 0.0,
            exposure:   0.0,
            friction:   cfg.start.friction,
            composure:  cfg.start.composure,
            scrutiny:   0.0,
            point_buy_pending: false,
        }
    }

    pub fn trend(&self, a: Ability) -> Trend {
        self.trends.get(&a).copied().unwrap_or_default()
    }

    pub fn set_trend(&mut self, a: Ability, t: Trend) {
        if t == Trend::Raise {
            self.trends.remove(&a);
        } else {
            self.trends.insert(a, t);
        }
    }
}

impl Default for CharacterStats {
    fn default() -> Self {
        CharacterStats::new(Abilities::all(10), &StatsConfig::default(), Tenths(0))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PointBuyRules {
    pub budget: u32,
    /// Every stat starts here.
    pub base:   u8,
    /// The highest a stat can be bought to, before the profession bonus.
    pub max:    u8,
    /// What it costs in total to buy a stat to each score.
    pub costs:  BTreeMap<u8, u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VitalRules {
    pub hp_base:         u32,
    pub hp_per_con:      u32,
    pub stamina_base:    u32,
    pub stamina_per_con: u32,
    /// Added per point of the Conditioning skill, rounded down.
    pub hp_per_conditioning:      f64,
    pub stamina_per_conditioning: f64,
}

/// A stat's chance to rise when one of its skills gains:
/// `chance × ((stat_max - stat) / 10) ^ exponent`.
#[derive(Debug, Clone, Deserialize)]
pub struct Growth {
    pub chance:   f64,
    pub exponent: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartValues {
    pub friction:  f32,
    pub composure: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Stage {
    pub name: String,
    pub min:  f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProfessionStats {
    pub plus2:     Ability,
    pub plus1:     Ability,
    /// A spread that spends the whole budget, for players who would rather
    /// not learn point-buy.
    pub suggested: Abilities,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StatsConfig {
    pub point_buy:    PointBuyRules,
    pub stat_max:     u8,
    pub total_max:    u32,
    /// Every stat of a character made before stats existed, before the profession bonus.
    pub legacy_value: u8,
    pub vitals:       VitalRules,
    pub growth:       Growth,
    pub start:        StartValues,
    pub attunement_stages: Vec<Stage>,
    /// By profession id from `data/world/creation.json`.
    pub professions:  HashMap<String, ProfessionStats>,
    #[serde(default)]
    pub carrying:     crate::carrying::Carrying,
}

impl Default for StatsConfig {
    fn default() -> Self {
        StatsConfig {
            point_buy: PointBuyRules {
                budget: 27,
                base:   8,
                max:    15,
                costs:  [(8, 0), (9, 1), (10, 2), (11, 3), (12, 4), (13, 5), (14, 7), (15, 9)].into_iter().collect(),
            },
            stat_max:     20,
            total_max:    90,
            legacy_value: 10,
            vitals: VitalRules {
                hp_base: 20, hp_per_con: 4, stamina_base: 50, stamina_per_con: 3,
                hp_per_conditioning: 0.5, stamina_per_conditioning: 0.5,
            },
            growth: Growth { chance: 0.06, exponent: 2.0 },
            start:  StartValues { friction: 80.0, composure: 80.0 },
            attunement_stages: [("unattuned", 0.0), ("early", 10.0), ("developed", 40.0), ("high", 75.0)]
                .into_iter().map(|(n, m)| Stage { name: n.to_string(), min: m }).collect(),
            professions: HashMap::new(),
            carrying: crate::carrying::Carrying::default(),
        }
    }
}

impl StatsConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Everything wrong with the settings, checked against the professions in
    /// `creation.json`; empty when they are usable.
    pub fn validate(&self, profession_ids: &[&str]) -> Vec<String> {
        let mut errors = Vec::new();
        let pb = &self.point_buy;
        if pb.base > pb.max {
            errors.push(format!("point_buy base {} is above max {}", pb.base, pb.max));
        }
        let mut last = None;
        for score in pb.base..=pb.max {
            match pb.costs.get(&score) {
                None => errors.push(format!("point_buy costs has no entry for {score}")),
                Some(&c) => {
                    if last.is_some_and(|l| c <= l) {
                        errors.push(format!("point_buy cost of {score} is not more than the score below it"));
                    }
                    last = Some(c);
                }
            }
        }
        for score in pb.costs.keys().filter(|s| !(pb.base..=pb.max).contains(*s)) {
            errors.push(format!("point_buy costs has an entry for {score}, outside {}..{}", pb.base, pb.max));
        }
        let v = &self.vitals;
        if v.hp_per_conditioning < 0.0 || v.stamina_per_conditioning < 0.0 {
            errors.push("vitals: the Conditioning bonuses cannot be negative".to_string());
        }
        if !(self.growth.chance > 0.0 && self.growth.chance <= 1.0) || self.growth.exponent < 0.0 {
            errors.push("growth: chance must be above 0 and at most 1, and exponent not negative".to_string());
        }
        if pb.costs.get(&pb.base) != Some(&0) {
            errors.push(format!("point_buy cost of the base score {} must be 0", pb.base));
        }
        if self.stat_max < pb.max.saturating_add(2) {
            errors.push(format!("stat_max {} leaves no room for a +2 bonus on {}", self.stat_max, pb.max));
        }
        if !(pb.base..=pb.max).contains(&self.legacy_value) {
            errors.push(format!("legacy_value {} is outside {}..{}", self.legacy_value, pb.base, pb.max));
        }
        let highest = self.highest_start_total().max(u32::from(self.legacy_value) * 6 + 3);
        if self.total_max < highest {
            errors.push(format!("total_max {} is below {highest}, the highest total a character can start with",
                self.total_max));
        }
        let base = Abilities::all(pb.base);
        if self.max_hp(&base, Tenths(0)) == 0 || self.max_stamina(&base, Tenths(0)) == 0 {
            errors.push("vitals give a maximum of 0 at the lowest score".to_string());
        }
        let mut stage_min = -1.0;
        for s in &self.attunement_stages {
            if s.min <= stage_min {
                errors.push(format!("attunement stage '{}' does not start above the one before it", s.name));
            }
            stage_min = s.min;
        }
        if self.attunement_stages.first().is_none_or(|s| s.min != 0.0) {
            errors.push("the first attunement stage must start at 0".to_string());
        }
        for id in profession_ids {
            if !self.professions.contains_key(*id) {
                errors.push(format!("profession '{id}' has no stats entry"));
            }
        }
        let mut ids: Vec<&String> = self.professions.keys().collect();
        ids.sort();
        for id in ids {
            let p = &self.professions[id];
            if !profession_ids.contains(&id.as_str()) {
                errors.push(format!("stats entry '{id}' is not a profession in creation.json"));
            }
            if p.plus2 == p.plus1 {
                errors.push(format!("profession '{id}' gives both bonuses to {}", p.plus2.short()));
            }
            match self.spent(&p.suggested) {
                Some(c) if c == pb.budget => {}
                Some(c) => errors.push(format!("profession '{id}' suggested stats cost {c}, not {}", pb.budget)),
                None    => errors.push(format!("profession '{id}' suggested stats are outside {}..{}", pb.base, pb.max)),
            }
        }
        let c = &self.carrying;
        let (w, v) = (&c.weight, &c.volume);
        if !(w.tiny <= w.light && w.light <= w.medium && w.medium <= w.heavy) {
            errors.push("carrying weights must rise from tiny to heavy".to_string());
        }
        if !(v.tiny <= v.small && v.small <= v.medium && v.medium <= v.large && v.large <= v.huge) {
            errors.push("carrying volumes must rise from tiny to huge".to_string());
        }
        if c.base == 0 {
            errors.push("carrying base must be above 0".to_string());
        }
        if !(c.hauling_from > 0.0 && c.hauling_from <= 1.0) {
            errors.push(format!("carrying hauling_from {} must be above 0 and at most 1", c.hauling_from));
        }
        errors
    }

    /// The highest six-stat total a fully spent sheet can reach, plus the +3 bonus.
    fn highest_start_total(&self) -> u32 {
        let pb = &self.point_buy;
        let budget = pb.budget as usize;
        let mut best: Vec<Option<u32>> = vec![None; budget + 1];
        best[0] = Some(0);
        for _ in 0..6 {
            let mut next = vec![None; budget + 1];
            for (spent, total) in best.iter().enumerate() {
                let Some(total) = total else { continue };
                for (&score, &cost) in pb.costs.range(pb.base..=pb.max) {
                    let at = spent + cost as usize;
                    if at <= budget {
                        let t = total + u32::from(score);
                        next[at] = Some(next[at].map_or(t, |old: u32| old.max(t)));
                    }
                }
            }
            best = next;
        }
        best.into_iter().flatten().max().unwrap_or(0) + 3
    }

    /// Points spent on bought scores, or None if any score cannot be bought.
    pub fn spent(&self, bought: &Abilities) -> Option<u32> {
        Ability::ALL.iter().map(|&a| self.point_buy.costs.get(&bought.get(a)).copied()).sum()
    }

    pub fn bonus(&self, profession: Option<&str>, a: Ability) -> u8 {
        let Some(p) = profession.and_then(|id| self.professions.get(id)) else { return 0 };
        if p.plus2 == a { 2 } else if p.plus1 == a { 1 } else { 0 }
    }

    pub fn with_bonus(&self, profession: Option<&str>, bought: &Abilities) -> Abilities {
        let mut out = *bought;
        for a in Ability::ALL {
            out.set(a, bought.get(a).saturating_add(self.bonus(profession, a)));
        }
        out
    }

    /// Stats of a character made before stats existed.
    pub fn legacy(&self, profession: Option<&str>) -> Abilities {
        self.with_bonus(profession, &Abilities::all(self.legacy_value))
    }

    pub fn max_hp(&self, a: &Abilities, conditioning: Tenths) -> u32 {
        let v = &self.vitals;
        v.hp_base + v.hp_per_con * u32::from(a.con) + (v.hp_per_conditioning * conditioning.points()) as u32
    }

    pub fn max_stamina(&self, a: &Abilities, conditioning: Tenths) -> u32 {
        let v = &self.vitals;
        v.stamina_base + v.stamina_per_con * u32::from(a.con) + (v.stamina_per_conditioning * conditioning.points()) as u32
    }

    /// The chance, from 0 to 1, that a stat at `score` rises with a skill gain.
    pub fn growth_chance(&self, score: u8) -> f64 {
        let room = f64::from(self.stat_max.saturating_sub(score)) / 10.0;
        (self.growth.chance * room.powf(self.growth.exponent)).clamp(0.0, 1.0)
    }

    pub fn stage(&self, attunement: f32) -> &str {
        self.attunement_stages.iter().rev()
            .find(|s| attunement >= s.min)
            .map_or("", |s| s.name.as_str())
    }
}

/// The point-buy sheet, used during creation and by `pointbuy`.
#[derive(Debug, Clone, PartialEq)]
pub struct PointBuy {
    pub bought: Abilities,
}

#[derive(Debug)]
pub enum SheetResult {
    /// Still choosing; a note to show above the sheet.
    Continue(String),
    Done,
    Back,
}

impl PointBuy {
    pub fn new(cfg: &StatsConfig) -> Self {
        PointBuy { bought: Abilities::all(cfg.point_buy.base) }
    }

    pub fn remaining(&self, cfg: &StatsConfig) -> u32 {
        cfg.point_buy.budget.saturating_sub(cfg.spent(&self.bought).unwrap_or(0))
    }

    /// The sheet itself; the caller adds the prompt line.
    pub fn screen(&self, cfg: &StatsConfig, profession: Option<&str>) -> String {
        let pb = &cfg.point_buy;
        let costs: Vec<String> = pb.costs.iter()
            .filter(|(s, _)| **s > pb.base && **s <= pb.max)
            .map(|(s, c)| format!("{s}:{c}"))
            .collect();
        let mut out = format!(
            "{{W}}Stats{{/}}: each starts at {} and can be bought up to {} with {} points.\n\
             Total cost of each score: {}\n\n\
             {{c}}  Stat               Bought  Bonus  Score{{/}}\n",
            pb.base, pb.max, pb.budget, costs.join("  "));
        for a in Ability::ALL {
            let bought = self.bought.get(a);
            let bonus = cfg.bonus(profession, a);
            let score = bought + bonus;
            let bonus_text = if bonus > 0 { format!("+{bonus}") } else { String::new() };
            out.push_str(&format!("  {:<13}{}    {:>3}    {:>3}    {:>3} ({:+})\n",
                a.name(), a.short(), bought, bonus_text, score, modifier(score)));
        }
        out.push_str(&format!("\n  Points left: {{W}}{}{{/}}\n\n", self.remaining(cfg)));
        out
    }

    pub fn input(&mut self, input: &str, cfg: &StatsConfig, profession: Option<&str>) -> SheetResult {
        let pb = &cfg.point_buy;
        let lower = input.trim().to_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        match words.as_slice() {
            ["back"] => SheetResult::Back,
            ["done"] => match self.remaining(cfg) {
                0 => SheetResult::Done,
                n => SheetResult::Continue(format!("{{R}}You still have {n} point(s) to spend.{{/}}\n\n")),
            },
            ["reset"] => {
                self.bought = Abilities::all(pb.base);
                SheetResult::Continue(String::new())
            }
            ["suggested"] => match profession.and_then(|id| cfg.professions.get(id)) {
                Some(p) => {
                    self.bought = p.suggested;
                    SheetResult::Continue(String::new())
                }
                None => SheetResult::Continue("{R}There is no suggested spread without a profession.{/}\n\n".to_string()),
            },
            [stat, value] => {
                let Some(a) = Ability::parse(stat) else {
                    return SheetResult::Continue(format!("{{R}}'{stat}' is not a stat.{{/}}\n\n"));
                };
                let Some(score) = value.parse::<u8>().ok().filter(|s| (pb.base..=pb.max).contains(s)) else {
                    return SheetResult::Continue(format!(
                        "{{R}}Choose a score from {} to {}, before the profession bonus.{{/}}\n\n", pb.base, pb.max));
                };
                let mut next = self.bought;
                next.set(a, score);
                match cfg.spent(&next) {
                    Some(c) if c <= pb.budget => {
                        self.bought = next;
                        SheetResult::Continue(String::new())
                    }
                    _ => SheetResult::Continue(format!(
                        "{{R}}{} {score} would cost more than the {} point(s) you have left.{{/}}\n\n",
                        a.short(), self.remaining(cfg) + pb.costs[&self.bought.get(a)])),
                }
            }
            _ => SheetResult::Continue("{R}That is not one of the choices below.{/}\n\n".to_string()),
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// The shipped rules with two professions, matching the creation tests.
    pub(crate) fn config() -> StatsConfig {
        let mut cfg = StatsConfig::default();
        let spread = |s, d, c, i, w, h| Abilities { str: s, dex: d, con: c, int: i, wis: w, cha: h };
        cfg.professions.insert("military".into(), ProfessionStats {
            plus2: Ability::Con, plus1: Ability::Str, suggested: spread(14, 13, 15, 10, 12, 8),
        });
        cfg.professions.insert("trade".into(), ProfessionStats {
            plus2: Ability::Cha, plus1: Ability::Int, suggested: spread(8, 12, 10, 14, 13, 15),
        });
        cfg
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::test_support::config;

    fn run(sheet: &mut PointBuy, inputs: &[&str]) -> String {
        let cfg = config();
        let mut last = String::new();
        for i in inputs {
            last = match sheet.input(i, &cfg, Some("military")) {
                SheetResult::Continue(note) => note,
                SheetResult::Done           => "DONE".into(),
                SheetResult::Back           => "BACK".into(),
            };
        }
        last
    }

    #[test]
    fn shipped_stats_are_valid_against_the_shipped_professions() {
        let creation = crate::creation::CreationConfig::load(Path::new("data/world/creation.json")).unwrap();
        let ids: Vec<&str> = creation.professions.iter().map(|p| p.id.as_str()).collect();
        let cfg = StatsConfig::load(Path::new("data/world/stats.json")).unwrap();
        assert_eq!(cfg.validate(&ids), Vec::<String>::new());
    }

    #[test]
    fn carrying_numbers_out_of_order_are_refused() {
        let mut cfg = StatsConfig::load(Path::new("data/world/stats.json")).unwrap();
        cfg.professions.clear();
        cfg.carrying.weight.light = 200;
        cfg.carrying.volume.huge = 0;
        cfg.carrying.hauling_from = 1.5;
        let errors = cfg.validate(&[]);
        assert!(errors.iter().any(|e| e.contains("weights must rise")), "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("volumes must rise")), "{errors:?}");
        assert!(errors.iter().any(|e| e.contains("hauling_from")), "{errors:?}");
        cfg.carrying.hauling_from = 0.0;
        assert!(cfg.validate(&[]).iter().any(|e| e.contains("hauling_from")), "0 would train empty-handed walks");
    }

    #[test]
    fn modifiers_follow_the_familiar_scale() {
        assert_eq!([3, 8, 9, 10, 11, 14, 17, 20].map(modifier), [-4, -1, -1, 0, 0, 2, 3, 5]);
    }

    #[test]
    fn abilities_parse_by_short_form_or_name() {
        assert_eq!(Ability::parse("STR"), Some(Ability::Str));
        assert_eq!(Ability::parse("wisdom"), Some(Ability::Wis));
        assert_eq!(Ability::parse("intel"), Some(Ability::Int));
        assert_eq!(Ability::parse("st"), None, "two letters are too few");
        assert_eq!(Ability::parse("luck"), None);
    }

    #[test]
    fn validate_reports_problems() {
        let mut cfg = config();
        cfg.point_buy.costs.remove(&12);
        cfg.professions.get_mut("trade").unwrap().plus1 = Ability::Cha;
        cfg.professions.get_mut("military").unwrap().suggested.str = 8;
        let errors = cfg.validate(&["military", "trade", "medical"]);
        for want in ["no entry for 12", "both bonuses to CHA", "suggested stats", "'medical' has no stats entry"] {
            assert!(errors.iter().any(|e| e.contains(want)), "{want}: {errors:?}");
        }
        assert!(config().validate(&["military"]).iter().any(|e| e.contains("'trade' is not a profession")));
        let mut cfg = config();
        cfg.point_buy.costs.insert(16, 12);
        cfg.total_max = 50;
        cfg.legacy_value = 25;
        cfg.vitals = VitalRules {
            hp_base: 0, hp_per_con: 0, stamina_base: 50, stamina_per_con: 3,
            hp_per_conditioning: -1.0, stamina_per_conditioning: 0.5,
        };
        cfg.growth.chance = 0.0;
        let errors = cfg.validate(&["military", "trade"]);
        for want in ["entry for 16", "total_max 50 is below", "legacy_value 25", "maximum of 0",
                     "Conditioning bonuses", "growth: chance"] {
            assert!(errors.iter().any(|e| e.contains(want)), "{want}: {errors:?}");
        }
    }

    #[test]
    fn the_highest_starting_total_is_three_fifteens_plus_the_bonus() {
        assert_eq!(config().highest_start_total(), 75 + 3);
    }

    #[test]
    fn point_buy_spends_and_refuses_overspending() {
        let cfg = config();
        let mut sheet = PointBuy::new(&cfg);
        assert_eq!(sheet.remaining(&cfg), 27);
        run(&mut sheet, &["str 15", "dex 15", "con 15"]);
        assert_eq!(sheet.remaining(&cfg), 0);
        let out = run(&mut sheet, &["int 9"]);
        assert!(out.contains("would cost more"), "{out}");
        assert_eq!(sheet.bought.int, 8);
        run(&mut sheet, &["con 14"]);
        assert_eq!(sheet.remaining(&cfg), 2, "lowering a score refunds the difference");
    }

    #[test]
    fn point_buy_refuses_scores_outside_the_range_and_unknown_stats() {
        let mut sheet = PointBuy::new(&config());
        assert!(run(&mut sheet, &["str 16"]).contains("from 8 to 15"));
        assert!(run(&mut sheet, &["str 7"]).contains("from 8 to 15"));
        assert!(run(&mut sheet, &["luck 12"]).contains("not a stat"));
        assert!(run(&mut sheet, &["dance"]).contains("not one of the choices"));
    }

    #[test]
    fn done_needs_every_point_spent() {
        let mut sheet = PointBuy::new(&config());
        assert!(run(&mut sheet, &["done"]).contains("27 point(s) to spend"));
        assert_eq!(run(&mut sheet, &["suggested", "done"]), "DONE");
        assert_eq!(run(&mut sheet, &["reset"]), "");
        assert_eq!(sheet.bought, Abilities::all(8));
        assert_eq!(run(&mut sheet, &["back"]), "BACK");
    }

    #[test]
    fn screen_shows_bonus_score_and_modifier() {
        let cfg = config();
        let mut sheet = PointBuy::new(&cfg);
        run(&mut sheet, &["suggested"]);
        let out = crate::color::colorize(&sheet.screen(&cfg, Some("military")), false);
        assert!(out.contains("Constitution CON     15     +2     17 (+3)"), "{out}");
        assert!(out.contains("Charisma     CHA      8             8 (-1)"), "{out}");
        assert!(out.contains("Points left: 0"), "{out}");
        assert!(out.lines().all(|l| l.chars().count() <= 80), "{out}");
    }

    #[test]
    fn vitals_follow_constitution_and_conditioning() {
        let cfg = config();
        assert_eq!(cfg.max_hp(&Abilities::all(10), Tenths(0)), 60);
        assert_eq!(cfg.max_stamina(&Abilities::all(10), Tenths(0)), 80);
        assert_eq!(cfg.max_hp(&Abilities { con: 13, ..Abilities::all(10) }, Tenths(0)), 72);
        assert_eq!(cfg.max_hp(&Abilities { con: 16, ..Abilities::all(10) }, Tenths(1000)), 134, "the design's example");
        assert_eq!(cfg.max_stamina(&Abilities::all(10), Tenths(205)), 90, "half a point per point, rounded down");
    }

    #[test]
    fn low_stats_grow_faster_than_high_ones() {
        let cfg = config();
        let pct = |s| (cfg.growth_chance(s) * 10000.0).round() / 100.0;
        assert_eq!([pct(8), pct(10), pct(17), pct(19), pct(20)], [8.64, 6.0, 0.54, 0.06, 0.0]);
    }

    #[test]
    fn legacy_stats_are_ten_plus_the_profession_bonus() {
        let cfg = config();
        let a = cfg.legacy(Some("military"));
        assert_eq!((a.con, a.str, a.dex), (12, 11, 10));
        assert_eq!(cfg.legacy(None), Abilities::all(10));
    }

    #[test]
    fn attunement_stages_by_value() {
        let cfg = config();
        assert_eq!([0.0, 9.9, 10.0, 74.0, 75.0, 100.0].map(|v| cfg.stage(v)),
                   ["unattuned", "unattuned", "early", "developed", "high", "high"]);
    }

    #[test]
    fn trends_default_to_raise_and_only_others_are_saved() {
        let mut s = CharacterStats::default();
        s.set_trend(Ability::Str, Trend::Lock);
        s.set_trend(Ability::Dex, Trend::Lower);
        s.set_trend(Ability::Dex, Trend::Raise);
        assert_eq!((s.trend(Ability::Str), s.trend(Ability::Dex)), (Trend::Lock, Trend::Raise));
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["trends"], serde_json::json!({ "str": "lock" }));
        assert!(json.get("point_buy_pending").is_none());
        let back: CharacterStats = serde_json::from_value(json).unwrap();
        assert_eq!(back, s);
    }
}
