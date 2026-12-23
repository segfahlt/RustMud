//! Skill checks, skill gains and the stat growth they bring. The design is
//! "How skills are learned" and "What trains each skill" in `design/skills.md`,
//! and "Growth" in `design/player-stats.md`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rand::Rng;

use super::*;
use crate::events::{Action, Actions, Actor, Event, EventKind, Listener};
use crate::skills::{SkillDef, SkillsConfig, Tenths, CONDITIONING};
use crate::stats::{modifier, Ability, StatsConfig, Trend};
use crate::world::hex::EvolutionStage;

pub const NAVIGATION:  &str = "navigation";
pub const XENOBIOLOGY: &str = "xenobiology";

/// Not saved: when each skill last gained, and whether the player has been
/// told that the cap holds their skills back.
#[derive(Debug, Clone, Default)]
pub struct Recent {
    last_gain:   HashMap<String, Instant>,
    told_cap:    bool,
    last_minute: Option<u64>,
    /// The last command that counted toward Insight; the same again does not.
    last_act:    Option<String>,
}

impl Recent {
    /// Whether `key` differs from the last command that counted, remembering it.
    pub fn new_act(&mut self, key: String) -> bool {
        self.last_act.replace(key.clone()) != Some(key)
    }

    pub fn forget_act(&mut self) {
        self.last_act = None;
    }

    /// Whether `minute` (real minutes since the epoch) is one not seen yet.
    pub fn new_minute(&mut self, minute: u64) -> bool {
        self.last_minute.replace(minute) != Some(minute)
    }

    /// No cooldown is still running and `minute` has not been counted, so
    /// forgetting this changes nothing: a relog in the same minute must not
    /// count that minute twice.
    pub fn idle_for(&self, cooldown: Duration, minute: u64) -> bool {
        self.last_gain.values().all(|t| t.elapsed() >= cooldown) && self.last_minute != Some(minute)
    }
}

#[derive(Debug)]
pub struct Rules<'a> {
    pub skills: &'a SkillsConfig,
    pub stats:  &'a StatsConfig,
}

#[derive(Debug)]
pub struct Attempt {
    pub success: bool,
    /// What the player is told about gains, one line each.
    pub lines:   Vec<String>,
}

/// Field skills (Field Sense, Relic Use, Psionics) need an Attunement stage
/// before they can be used or trained at all.
/// Whether practice can raise this skill for this player at all.
pub fn can_learn(p: &Player, def: &SkillDef, rules: &Rules) -> bool {
    (p.skills.value(&def.id) > Tenths(0) || def.untrained) && attuned_enough(p, def, rules.stats)
}

pub fn stage_reached(p: &Player, needed: &str, stats: &StatsConfig) -> bool {
    let reached = stats.attunement_stages.iter().filter(|s| p.stats.attunement >= s.min).count();
    stats.attunement_stages.iter().position(|s| s.name == needed).is_some_and(|i| i < reached)
}

fn attuned_enough(p: &Player, def: &SkillDef, stats: &StatsConfig) -> bool {
    let Some(needed) = &def.attunement else { return true };
    stage_reached(p, needed, stats)
}

/// The chance of success in percent; 0 when the skill cannot be used at all.
pub fn success_chance(p: &Player, def: &SkillDef, difficulty: f64, rules: &Rules) -> i32 {
    let value = p.skills.value(&def.id);
    if (value == Tenths(0) && !def.untrained) || !attuned_enough(p, def, rules.stats) {
        return 0;
    }
    let c = &rules.skills.training.check;
    let mods: i32 = def.stats.iter().map(|&a| modifier(p.stats.abilities.get(a))).sum();
    let modifier = mods.div_euclid(def.stats.len().max(1) as i32);
    let edge = (value.points() - difficulty).round() as i32;
    (c.base + edge + c.per_modifier * modifier).clamp(c.min, c.max)
}

/// The chance, from 0 to 1, that a use of the skill raises it, before the
/// challenge rule and the cooldown.
pub fn gain_chance(p: &Player, def: &SkillDef, rules: &Rules) -> f64 {
    let g = &rules.skills.training.gain;
    let value = p.skills.value(&def.id).points();
    let helpers = def.related.iter().filter(|r| p.skills.value(r).points() >= g.related_min).count();
    let boost = (1.0 + g.related_bonus * helpers as f64).min(g.related_max);
    (g.chance * (1.0 - value / g.scale) * boost).clamp(0.0, 1.0)
}

/// Uses a skill on a task: rolls for success and may raise the skill.
pub fn attempt(p: &mut Player, recent: &mut Recent, skill: &str, difficulty: f64, rules: &Rules,
               rng: &mut impl Rng, now: Instant) -> Attempt {
    let Some(def) = rules.skills.skill(skill) else { return Attempt { success: false, lines: vec![] } };
    let chance = success_chance(p, def, difficulty, rules);
    let success = chance > 0 && rng.gen_range(0..100) < chance;
    let lines = practise(p, recent, skill, difficulty, rules, rng, now);
    Attempt { success, lines }
}

/// Exercises a skill on a task of `difficulty` points, with no roll for
/// success. Returns what the player is told: nothing, or the gain.
pub fn practise(p: &mut Player, recent: &mut Recent, skill: &str, difficulty: f64, rules: &Rules,
                rng: &mut impl Rng, now: Instant) -> Vec<String> {
    practise_with(p, recent, skill, difficulty, 1.0, rules, rng, now)
}

/// `practise` with the gain chance multiplied by `boost`, as a teacher does.
#[allow(clippy::too_many_arguments)]
pub fn practise_with(p: &mut Player, recent: &mut Recent, skill: &str, difficulty: f64, boost: f64, rules: &Rules,
                     rng: &mut impl Rng, now: Instant) -> Vec<String> {
    let Some(def) = rules.skills.skill(skill) else { return vec![] };
    let g = &rules.skills.training.gain;
    let value = p.skills.value(skill);
    if p.skills.trend(skill) != Trend::Raise || value >= Tenths::MAX || !attuned_enough(p, def, rules.stats) {
        return vec![];
    }
    // Skills that cannot be used untrained cannot be learned by failing at them.
    if value == Tenths(0) && !def.untrained {
        return vec![];
    }
    if value.points() - difficulty > g.challenge_margin {
        return vec![];
    }
    let cooling = recent.last_gain.get(skill)
        .is_some_and(|&t| now.duration_since(t) < Duration::from_secs(g.cooldown_secs));
    if cooling || !rng.gen_bool((gain_chance(p, def, rules) * boost).clamp(0.0, 1.0)) {
        return vec![];
    }
    let mut lines = Vec::new();
    let mut gave_way = None;
    if p.skills.total() >= rules.skills.cap * 10 {
        let lowering = p.skills.entries()
            .filter(|(id, e)| e.trend == Trend::Lower && e.value > Tenths(0) && id.as_str() != skill)
            .max_by_key(|(id, e)| (e.value, std::cmp::Reverse((*id).clone())))
            .map(|(id, _)| id.clone());
        let Some(other) = lowering else {
            if !std::mem::replace(&mut recent.told_cap, true) {
                lines.push(format!("{{y}}Your skills are at the cap of {} points, so {} cannot rise. \
                    Set a skill to lower with 'skill <name> lower' to make room.{{/}}\n", rules.skills.cap, def.name));
            }
            return lines;
        };
        gave_way = Some(other);
    }
    recent.told_cap = false;
    recent.last_gain.insert(skill.to_string(), now);
    let conditioning = skill == CONDITIONING || gave_way.as_deref() == Some(CONDITIONING);
    with_vitals(p, rules.stats, conditioning, |p| {
        if let Some(other) = &gave_way {
            p.skills.set_value(other, Tenths(p.skills.value(other).0 - 1));
        }
        p.skills.set_value(skill, Tenths(value.0 + 1));
    });
    let mut line = format!("{{*}}{{W}}Your {} improves to {}.{{/}}", def.name, p.skills.value(skill));
    if let Some(other) = &gave_way {
        let name = rules.skills.skill(other).map_or(other.as_str(), |d| d.name.as_str());
        line.push_str(&format!(" {{c}}{name} gives way, to {}.{{/}}", p.skills.value(other)));
    }
    lines.push(line + "\n");
    lines.extend(grow_stat(p, def, rules, rng));
    lines
}

/// A skill gain's chance to raise one of the skill's governing stats.
fn grow_stat(p: &mut Player, def: &SkillDef, rules: &Rules, rng: &mut impl Rng) -> Option<String> {
    let cfg = rules.stats;
    if p.stats.point_buy_pending || def.stats.is_empty() {
        return None;
    }
    let stat = def.stats[rng.gen_range(0..def.stats.len())];
    let score = p.stats.abilities.get(stat);
    if p.stats.trend(stat) != Trend::Raise || score >= cfg.stat_max || !rng.gen_bool(cfg.growth_chance(score)) {
        return None;
    }
    let mut gave_way = None;
    if p.stats.abilities.total() >= cfg.total_max {
        let other = Ability::ALL.into_iter()
            .filter(|&a| a != stat && p.stats.trend(a) == Trend::Lower && p.stats.abilities.get(a) > cfg.point_buy.base)
            .max_by_key(|&a| p.stats.abilities.get(a))?;
        gave_way = Some(other);
    }
    let con = stat == Ability::Con || gave_way == Some(Ability::Con);
    with_vitals(p, cfg, con, |p| {
        if let Some(other) = gave_way {
            p.stats.abilities.set(other, p.stats.abilities.get(other) - 1);
        }
        p.stats.abilities.set(stat, score + 1);
    });
    let mut line = format!("{{*}}{{W}}Your {} rises to {}.{{/}}", stat.name(), score + 1);
    if let Some(other) = gave_way {
        line.push_str(&format!(" {{c}}{} gives way, to {}.{{/}}", other.name(), p.stats.abilities.get(other)));
    }
    Some(line + "\n")
}

/// Makes a change that may move the maximum health and stamina: a rise adds
/// to the current values too, a fall only caps them.
fn with_vitals(p: &mut Player, cfg: &StatsConfig, affects: bool, change: impl FnOnce(&mut Player)) {
    let (old_hp, old_sp) = (p.max_hp(cfg), p.max_stamina(cfg));
    change(p);
    if !affects {
        return;
    }
    let (hp, sp) = (p.max_hp(cfg), p.max_stamina(cfg));
    p.core.max_health = hp;
    p.core.health = (p.core.health + hp.saturating_sub(old_hp)).min(hp);
    p.stats.stamina = (p.stats.stamina + sp.saturating_sub(old_sp)).min(sp);
}

impl GameState {
    /// `training::attempt` for a connected player.
    pub fn attempt(&mut self, client_id: u32, skill: &str, difficulty: f64) -> Attempt {
        let rules = Rules { skills: &self.skills_cfg, stats: &self.stats_cfg };
        let (Some(p), Some(def)) = (self.players.get(&client_id), self.skills_cfg.skill(skill)) else {
            return Attempt { success: false, lines: vec![] };
        };
        let chance = success_chance(p, def, difficulty, &rules);
        let success = chance > 0 && rand::thread_rng().gen_range(0..100) < chance;
        Attempt { success, lines: self.practise(client_id, skill, difficulty) }
    }

    /// `training::practise` for a connected player, faster with a teacher beside them.
    pub fn practise(&mut self, client_id: u32, skill: &str, difficulty: f64) -> Vec<String> {
        let teacher = self.teacher_for(client_id, skill);
        let boost = if teacher.is_some() { self.skills_cfg.training.teaching.multiplier } else { 1.0 };
        let rules = Rules { skills: &self.skills_cfg, stats: &self.stats_cfg };
        let Some(p) = self.players.get_mut(&client_id) else { return vec![] };
        let before = p.skills.value(skill);
        let recent = self.recent.entry(p.character_id.clone()).or_default();
        let mut lines = practise_with(p, recent, skill, difficulty, boost, &rules, &mut rand::thread_rng(), Instant::now());
        if let Some(t) = teacher
            && self.players.get(&client_id).is_some_and(|p| p.skills.value(skill) > before)
        {
            self.taught_gain(client_id, t, skill, &mut lines);
        }
        lines
    }
}

fn stage_key(stage: EvolutionStage) -> &'static str {
    match stage {
        EvolutionStage::Pristine => "pristine",
        EvolutionStage::Marked   => "marked",
        EvolutionStage::Path     => "path",
        EvolutionStage::Footpath => "footpath",
        EvolutionStage::Trail    => "trail",
        EvolutionStage::Road     => "road",
    }
}

/// Arriving in an outdoor area on foot, from another area or out of a
/// building, trains Conditioning and Navigation: more on ground few have
/// walked and, for Navigation, where the field is dense. Teleports and logins
/// train nothing.
#[derive(Debug)]
pub struct Exercise;

impl Listener for Exercise {
    fn name(&self) -> &'static str { "exercise" }

    fn kinds(&self) -> &'static [EventKind] { &[EventKind::Arrive] }

    fn after(&self, ev: &Event, state: &GameState, act: &mut Actions) {
        let Some(Actor::Player(id)) = ev.actor else { return };
        if !matches!(ev.route, Route::Exit(_) | Route::Outside) {
            return;
        }
        let PlayerLocation::Area { zone_q, zone_r, area_id } = ev.place else { return };
        let zone = HexCoord::new(zone_q, zone_r);
        let (Some(z), Some(area)) = (state.world.get_zone(zone), state.world.get_area(AreaRef { zone, area_id })) else {
            return;
        };
        let e = &state.skills_cfg.training.exertion;
        let Some(&ground) = e.stages.get(stage_key(area.evolution.stage)) else { return };
        act.practise(id, CONDITIONING, ground);
        act.practise(id, NAVIGATION, ground + e.navigation_coherence * f64::from(z.coherence));
        // A heavy load trains Hauling: at half the limit a task of 50, at the limit 100.
        let carry = &state.stats_cfg.carrying;
        if let Some(p) = state.players.get(&id) {
            let share = f64::from(carry.load(p, &state.world.object_registry)) / f64::from(carry.limit(p).max(1));
            if share >= carry.hauling_from {
                act.practise(id, crate::carrying::HAULING, 100.0 * share);
            }
        }
    }
}

/// Applies an `Action::Practise` from a listener. The lines follow the
/// command's own output, so a gain from walking reads after the new place.
pub(crate) fn apply(state: &mut GameState, action: Action) {
    if let Action::Practise { player, skill, difficulty } = action {
        let lines = state.practise(player, skill, difficulty);
        if !lines.is_empty() {
            state.notes.entry(player).or_default().extend(lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn configs() -> (SkillsConfig, StatsConfig) {
        (SkillsConfig::load(std::path::Path::new("data/world/skills.json")).unwrap(),
         StatsConfig::load(std::path::Path::new("data/world/stats.json")).unwrap())
    }

    fn player(skills: &[(&str, u16)]) -> Player {
        let mut p = Player::new(MobCore::new(1, "Tester", 60, PlayerLocation::room(1)), "tester");
        for &(id, v) in skills {
            p.skills.set_value(id, Tenths(v * 10));
        }
        p
    }

    /// Gains always roll true; stat growth never does unless asked.
    fn sure(skills: &mut SkillsConfig, stats: &mut StatsConfig, stat_growth: bool) {
        skills.training.gain.chance = 1.0;
        skills.training.gain.scale = 1e9;
        stats.growth.chance = if stat_growth { 1.0 } else { 1e-12 };
        stats.growth.exponent = 0.0;
    }

    #[test]
    fn the_check_follows_skill_difficulty_and_stat() {
        let (skills, stats) = configs();
        let rules = Rules { skills: &skills, stats: &stats };
        let medicine = skills.skill("medicine").unwrap();
        let mut p = player(&[("medicine", 30)]);
        p.stats.abilities = crate::stats::Abilities::all(10);
        assert_eq!(success_chance(&p, medicine, 30.0, &rules), 50, "even task, average stats");
        assert_eq!(success_chance(&p, medicine, 10.0, &rules), 70);
        assert_eq!(success_chance(&p, medicine, 90.0, &rules), 5, "never below the minimum");
        p.stats.abilities.set(Ability::Wis, 16);
        p.stats.abilities.set(Ability::Int, 14);
        assert_eq!(success_chance(&p, medicine, 30.0, &rules), 50 + 5 * 2, "the mean of +3 and +2, rounded down");
        let surgery = skills.skill("surgery").unwrap();
        assert_eq!(success_chance(&p, surgery, 0.0, &rules), 0, "surgery cannot be tried untrained");
        let (mut sure_skills, mut sure_stats) = configs();
        sure(&mut sure_skills, &mut sure_stats, false);
        let sure_rules = Rules { skills: &sure_skills, stats: &sure_stats };
        let tried = attempt(&mut p, &mut Recent::default(), "surgery", 0.0, &sure_rules,
                            &mut StdRng::seed_from_u64(7), Instant::now());
        assert!(!tried.success && tried.lines.is_empty(), "nor learned by failing at it");
        assert_eq!(p.skills.value("surgery"), Tenths(0));
        let field = skills.skill("field_sense").unwrap();
        p.skills.set_value("field_sense", Tenths(500));
        assert_eq!(success_chance(&p, field, 0.0, &rules), 0, "not before the Attunement stage");
        p.stats.attunement = 10.0;
        assert!(success_chance(&p, field, 0.0, &rules) > 0);
    }

    #[test]
    fn the_gain_chance_falls_as_the_skill_rises_and_related_skills_help() {
        let (mut skills, stats) = configs();
        skills.skills.iter_mut().find(|s| s.id == NAVIGATION).unwrap().related = vec!["tracking".into(), "botany".into()];
        let rules = Rules { skills: &skills, stats: &stats };
        let def = skills.skill(NAVIGATION).unwrap();
        let pct = |p: &Player| (gain_chance(p, def, &rules) * 1000.0).round() / 10.0;
        assert_eq!(pct(&player(&[])), 25.0);
        assert_eq!(pct(&player(&[("navigation", 60)])), 12.5);
        assert_eq!(pct(&player(&[("navigation", 60), ("tracking", 39)])), 12.5, "below 40 does not help");
        assert_eq!(pct(&player(&[("navigation", 60), ("tracking", 40)])), 15.6, "a quarter more");
        assert_eq!(pct(&player(&[("navigation", 60), ("tracking", 40), ("botany", 90)])), 18.8);
    }

    #[test]
    fn a_gain_adds_a_tenth_and_says_so() {
        let (mut skills, mut stats) = configs();
        sure(&mut skills, &mut stats, false);
        let rules = Rules { skills: &skills, stats: &stats };
        let mut p = player(&[("navigation", 12)]);
        let mut recent = Recent::default();
        let mut rng = StdRng::seed_from_u64(1);
        let lines = practise(&mut p, &mut recent, NAVIGATION, 30.0, &rules, &mut rng, Instant::now());
        assert_eq!(p.skills.value(NAVIGATION), Tenths(121));
        assert_eq!(lines, ["{*}{W}Your Navigation improves to 12.1.{/}\n"]);
    }

    #[test]
    fn no_gain_from_easy_tasks_too_soon_or_unless_raising() {
        let (mut skills, mut stats) = configs();
        sure(&mut skills, &mut stats, false);
        let rules = Rules { skills: &skills, stats: &stats };
        let mut rng = StdRng::seed_from_u64(2);
        let now = Instant::now();
        let mut p = player(&[("navigation", 40)]);
        let mut recent = Recent::default();
        assert!(practise(&mut p, &mut recent, NAVIGATION, 14.0, &rules, &mut rng, now).is_empty(), "26 below");
        assert_eq!(practise(&mut p, &mut recent, NAVIGATION, 15.0, &rules, &mut rng, now).len(), 1, "25 below still counts");
        let later = now + Duration::from_secs(29);
        assert!(practise(&mut p, &mut recent, NAVIGATION, 50.0, &rules, &mut rng, later).is_empty(), "cooldown");
        let later = now + Duration::from_secs(30);
        assert_eq!(practise(&mut p, &mut recent, NAVIGATION, 50.0, &rules, &mut rng, later).len(), 1);
        for trend in [Trend::Lower, Trend::Lock] {
            p.skills.set_trend(NAVIGATION, trend);
            let before = p.skills.value(NAVIGATION);
            let much_later = now + Duration::from_secs(600);
            assert!(practise(&mut p, &mut Recent::default(), NAVIGATION, 50.0, &rules, &mut rng, much_later).is_empty());
            assert_eq!(p.skills.value(NAVIGATION), before, "{trend:?}");
        }
        assert!(practise(&mut p, &mut recent, "juggling", 50.0, &rules, &mut rng, now).is_empty());
    }

    #[test]
    fn at_the_cap_a_lowering_skill_gives_way_or_the_player_is_told_once() {
        let (mut skills, mut stats) = configs();
        sure(&mut skills, &mut stats, false);
        skills.cap = 50;
        let rules = Rules { skills: &skills, stats: &stats };
        let mut rng = StdRng::seed_from_u64(3);
        let t = Instant::now();
        let mut p = player(&[("navigation", 20), ("botany", 30)]);
        let mut recent = Recent::default();
        let lines = practise(&mut p, &mut recent, NAVIGATION, 30.0, &rules, &mut rng, t);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("cap of 50 points, so Navigation cannot rise"), "{lines:?}");
        assert_eq!(p.skills.value(NAVIGATION), Tenths(200));
        assert!(practise(&mut p, &mut recent, NAVIGATION, 30.0, &rules, &mut rng, t).is_empty(), "told once");
        p.skills.set_trend("botany", Trend::Lower);
        let lines = practise(&mut p, &mut recent, NAVIGATION, 30.0, &rules, &mut rng, t);
        assert_eq!((p.skills.value(NAVIGATION), p.skills.value("botany")), (Tenths(201), Tenths(299)));
        assert!(lines[0].contains("Botany gives way, to 29.9."), "{lines:?}");
        assert_eq!(p.skills.total(), 500, "the total stays at the cap");
    }

    #[test]
    fn conditioning_raises_health_and_stamina_with_it() {
        let (mut skills, mut stats) = configs();
        sure(&mut skills, &mut stats, false);
        let rules = Rules { skills: &skills, stats: &stats };
        let mut p = player(&[(CONDITIONING, 0)]);
        p.skills.set_value(CONDITIONING, Tenths(19));
        p.core.max_health = p.max_hp(&stats);
        p.core.health = 30;
        p.stats.stamina = 10;
        let (hp, sp) = (p.max_hp(&stats), p.max_stamina(&stats));
        practise(&mut p, &mut Recent::default(), CONDITIONING, 50.0, &rules, &mut StdRng::seed_from_u64(4), Instant::now());
        assert_eq!(p.skills.value(CONDITIONING), Tenths(20));
        assert_eq!((p.core.max_health, p.max_stamina(&stats)), (hp + 1, sp + 1), "2.0 points of Conditioning add 1");
        assert_eq!((p.core.health, p.stats.stamina), (31, 11), "the rise is added to the current values");
    }

    #[test]
    fn a_gain_can_raise_a_governing_stat() {
        let (mut skills, mut stats) = configs();
        sure(&mut skills, &mut stats, true);
        let rules = Rules { skills: &skills, stats: &stats };
        let mut p = player(&[]);
        p.stats.abilities = crate::stats::Abilities::all(10);
        let lines = practise(&mut p, &mut Recent::default(), CONDITIONING, 50.0, &rules,
                             &mut StdRng::seed_from_u64(5), Instant::now());
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[1], "{*}{W}Your Constitution rises to 11.{/}\n");
        assert_eq!(p.stats.abilities.con, 11);
        assert_eq!(p.core.max_health, p.max_hp(&stats), "CON moves the maximum");
    }

    #[test]
    fn stats_stop_at_their_caps_unless_one_gives_way() {
        let (mut skills, mut stats) = configs();
        sure(&mut skills, &mut stats, true);
        let rules = Rules { skills: &skills, stats: &stats };
        let mut rng = StdRng::seed_from_u64(6);
        let t = Instant::now();
        let gain = |p: &mut Player, rng: &mut StdRng| practise(p, &mut Recent::default(), CONDITIONING, 50.0, &rules, rng, t);
        let mut p = player(&[]);
        p.stats.abilities = crate::stats::Abilities { str: 15, dex: 15, con: 15, int: 15, wis: 15, cha: 15 };
        assert_eq!(gain(&mut p, &mut rng).len(), 1, "total at 90: no stat rises");
        assert_eq!(p.stats.abilities.con, 15);
        p.stats.set_trend(Ability::Cha, Trend::Lower);
        let lines = gain(&mut p, &mut rng);
        assert_eq!((p.stats.abilities.con, p.stats.abilities.cha), (16, 14));
        assert!(lines[1].contains("Charisma gives way, to 14."), "{lines:?}");
        p.stats.abilities = crate::stats::Abilities { con: 20, ..crate::stats::Abilities::all(10) };
        assert_eq!(gain(&mut p, &mut rng).len(), 1, "20 is the most");
        p.stats.abilities.con = 12;
        p.stats.set_trend(Ability::Con, Trend::Lock);
        assert_eq!(gain(&mut p, &mut rng).len(), 1, "a locked stat stays");
        p.stats.set_trend(Ability::Con, Trend::Raise);
        p.stats.point_buy_pending = true;
        assert_eq!(gain(&mut p, &mut rng).len(), 1, "not before point-buy");
    }

    mod through_execute {
        use super::*;
        use super::super::super::test_support::*;
        use crate::world::MonsterTemplate;

        /// The shipped rules, with every gain certain and no stat growth;
        /// `check` fixes the chance of success in percent.
        fn state(check: i32) -> GameState {
            let mut state = make_state();
            (state.skills_cfg, state.stats_cfg) = configs();
            sure(&mut state.skills_cfg, &mut state.stats_cfg, false);
            let c = &mut state.skills_cfg.training.check;
            (c.min, c.max) = (check, check);
            state
        }

        fn value(state: &GameState, skill: &str) -> Tenths {
            state.players[&CLIENT].skills.value(skill)
        }

        fn told(state: &mut GameState) -> String {
            state.take_outbox().into_iter().filter(|(id, _)| *id == CLIENT).map(|(_, t)| t).collect()
        }

        #[test]
        fn walking_outdoors_trains_conditioning_and_navigation() {
            let mut s = state(50);
            set_stage(&mut s, EvolutionStage::Pristine);
            told(&mut s);
            execute(Command::Go(Direction::North), CLIENT, &mut s);
            assert_eq!((value(&s, CONDITIONING), value(&s, NAVIGATION)), (Tenths(1), Tenths(1)));
            assert!(told(&mut s).is_empty(), "nothing waits in the outbox");
            let (out, _) = execute(Command::Look(None), CLIENT, &mut s);
            assert!(!out.contains("improves"), "{out}");
            execute(Command::Go(Direction::South), CLIENT, &mut s);
            s.recent.clear();
            let (out, _) = execute(Command::Go(Direction::North), CLIENT, &mut s);
            let place = describe_location(CLIENT, &s);
            assert!(out.starts_with(&place), "the new place comes first: {out}");
            assert!(out[place.len()..].starts_with("{*}{W}Your Conditioning improves to 0."), "then the gain: {out}");
            let before = value(&s, CONDITIONING);
            execute(Command::Go(Direction::South), CLIENT, &mut s);
            assert_eq!(value(&s, CONDITIONING), before, "within the cooldown");
        }

        #[test]
        fn walking_with_a_heavy_load_trains_hauling() {
            let mut s = state(50);
            set_stage(&mut s, EvolutionStage::Pristine);
            execute(Command::Go(Direction::North), CLIENT, &mut s);
            assert_eq!(value(&s, crate::carrying::HAULING), Tenths(0), "an empty-handed walk");
            execute(Command::Go(Direction::South), CLIENT, &mut s);
            s.recent.clear();
            let limit = s.stats_cfg.carrying.limit(&s.players[&CLIENT]);
            let mut rock = s.world.object_registry["gate"].clone();
            (rock.id, rock.category, rock.flags) = ("rock".into(), crate::world::object::ObjectCategory::Component,
                                                    vec![crate::world::object::ObjectFlag::Stackable]);
            s.world.object_registry.insert("rock".into(), rock);
            let each = s.stats_cfg.carrying.class_weight(s.world.object_registry["rock"].weight);
            s.players.get_mut(&CLIENT).unwrap().inventory
                .push(crate::world::ObjectInstance::new_stack("rock", limit * 6 / 10 / each));
            execute(Command::Go(Direction::North), CLIENT, &mut s);
            assert_eq!(value(&s, crate::carrying::HAULING), Tenths(1), "over half the limit");
        }

        #[test]
        fn stepping_out_of_a_building_counts_and_a_teleport_does_not() {
            let mut s = state(50);
            set_stage(&mut s, EvolutionStage::Pristine);
            s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
            execute(Command::Go(Direction::South), CLIENT, &mut s);
            assert_eq!(s.players[&CLIENT].core.location, PlayerLocation::area(HexCoord::new(0, 0), 2));
            assert_eq!(value(&s, CONDITIONING), Tenths(1), "out through the gate");
            s.recent.clear();
            crate::game::teleport(start_loc(), CLIENT, &mut s);
            assert_eq!(value(&s, CONDITIONING), Tenths(1));
        }

        #[test]
        fn logging_out_keeps_a_running_cooldown_or_this_minute_only() {
            let mut s = state(50);
            set_stage(&mut s, EvolutionStage::Pristine);
            execute(Command::Go(Direction::North), CLIENT, &mut s);
            s.remove_player(CLIENT);
            assert!(s.recent.contains_key("tester"), "a fresh gain is still cooling down");
            assert!(s.recent["tester"].idle_for(Duration::ZERO, 0) && !s.recent["tester"].idle_for(Duration::from_secs(30), 0));
            s.skills_cfg.training.gain.cooldown_secs = 0;
            s.add_player(CLIENT, "tester", "Tester", start_loc());
            s.remove_player(CLIENT);
            assert!(s.recent.contains_key("tester"), "the minute just counted is kept");
            s.recent.get_mut("tester").unwrap().last_minute = Some(0);
            s.add_player(CLIENT, "tester", "Tester", start_loc());
            s.remove_player(CLIENT);
            assert!(!s.recent.contains_key("tester"), "nothing left to remember");
        }

        #[test]
        fn a_road_trains_nothing_once_the_skill_is_past_it() {
            let mut s = state(50);
            set_stage(&mut s, EvolutionStage::Road);
            s.players.get_mut(&CLIENT).unwrap().skills.set_value(CONDITIONING, Tenths(400));
            execute(Command::Go(Direction::North), CLIENT, &mut s);
            assert_eq!(value(&s, CONDITIONING), Tenths(400), "road is 10, more than 25 below 40");
            assert_eq!(value(&s, NAVIGATION), Tenths(1), "Navigation counts the field as well");
        }

        #[test]
        fn a_treatment_that_works_heals_fully_and_trains_medicine() {
            let mut s = make_state_with_consumables();
            let check = state(100);
            (s.skills_cfg, s.stats_cfg) = (check.skills_cfg, check.stats_cfg);
            s.players.get_mut(&CLIENT).unwrap().core.health = 10;
            let (out, _) = execute(Command::UseItem("stimpak".into()), CLIENT, &mut s);
            assert_eq!(s.players[&CLIENT].core.health, 60);
            assert!(out.contains("injector") && out.contains("Your Medicine improves to 0.1."), "{out}");
        }

        #[test]
        fn a_treatment_that_goes_badly_heals_half() {
            let mut s = make_state_with_consumables();
            let check = state(0);
            (s.skills_cfg, s.stats_cfg) = (check.skills_cfg, check.stats_cfg);
            s.players.get_mut(&CLIENT).unwrap().core.health = 10;
            let (out, _) = execute(Command::UseItem("stimpak".into()), CLIENT, &mut s);
            assert_eq!(s.players[&CLIENT].core.health, 35);
            assert!(out.contains("goes badly"), "{out}");
        }

        #[test]
        fn treating_no_wound_and_eating_train_nothing() {
            let mut s = make_state_with_consumables();
            let check = state(0);
            (s.skills_cfg, s.stats_cfg) = (check.skills_cfg, check.stats_cfg);
            let (out, _) = execute(Command::UseItem("stimpak".into()), CLIENT, &mut s);
            assert!(!out.contains("goes badly") && !out.contains("improves"), "unhurt: {out}");
            s.players.get_mut(&CLIENT).unwrap().core.health = 10;
            execute(Command::Eat("ration".into()), CLIENT, &mut s);
            assert_eq!(value(&s, "medicine"), Tenths(0));
            assert_eq!(s.players[&CLIENT].core.health, 30, "food heals as before");
        }

        #[test]
        fn examining_a_creature_trains_xenobiology_and_a_glance_does_not() {
            let mut s = state(50);
            let tmpl: MonsterTemplate = serde_json::from_value(serde_json::json!({
                "id": "murththex", "names": ["murththex"], "short": "a murththex",
                "description": "A low, many-legged scavenger.", "room_look": "A murththex scavenges here.",
                "health_min": 5, "health_max": 5, "food_chain_tier": "scavenger",
                "combat": { "attack": 1, "defense": 1, "damage_min": 1, "damage_max": 2, "xp_value": 1 },
            })).unwrap();
            s.world.mob_registry.insert(tmpl.id.clone(), tmpl.clone());
            s.monsters.insert(900, crate::mob::MonsterInstance::spawn(900, &tmpl, start_loc()));
            execute(Command::LookAt("mur".into()), CLIENT, &mut s);
            assert_eq!(value(&s, XENOBIOLOGY), Tenths(0));
            let (out, _) = execute(Command::Examine("mur".into()), CLIENT, &mut s);
            assert!(out.ends_with("{*}{W}Your Xenobiology improves to 0.1.{/}\n"), "{out}");
            s.players.get_mut(&CLIENT).unwrap().skills.set_value(XENOBIOLOGY, Tenths(460));
            s.recent.clear();
            execute(Command::Examine("mur".into()), CLIENT, &mut s);
            assert_eq!(value(&s, XENOBIOLOGY), Tenths(460), "a scavenger (20) teaches nothing at 46");
        }
    }
}
