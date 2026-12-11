//! `study`: Insight, earned by playing, spent at once on skill from a data
//! chip or the Earth archive. The design is "Study" in `design/skills.md`.

use super::*;
use crate::skills::{Found, SkillDef, StudyRules, Tenths};
use crate::stats::Trend;
use crate::world::object::StudyUse;

/// What a command did, for Insight.
#[derive(Debug)]
pub enum Activity {
    /// The player changed place: always real, however often it repeats.
    Moved,
    /// Anything else that acts, keyed by the command; the same again does not count.
    Did(String),
}

impl GameState {
    /// An activity makes its real minute an active one. A trigger repeating
    /// `look` earns nothing, nor one repeating any other single command.
    pub fn note_activity(&mut self, client_id: u32, minute: u64, act: Activity) {
        let Some(p) = self.players.get(&client_id) else { return };
        let recent = self.recent.entry(p.character_id.clone()).or_default();
        let counts = match act {
            Activity::Moved    => { recent.forget_act(); true }
            Activity::Did(key) => recent.new_act(key),
        };
        if counts {
            self.count_minute(client_id, minute);
        }
    }

    fn count_minute(&mut self, client_id: u32, minute: u64) {
        let rules = &self.skills_cfg.training.study;
        let Some(p) = self.players.get_mut(&client_id) else { return };
        if self.recent.entry(p.character_id.clone()).or_default().new_minute(minute) {
            p.study.active_minute(rules);
        }
    }
}

/// Where the player could study: an archive terminal here, and whether
/// carried chips can be read (a terminal here, or a reader carried).
#[derive(Debug)]
struct Devices {
    archive: bool,
    reader:  bool,
}

fn devices(p: &Player, state: &GameState) -> Devices {
    let registry = &state.world.object_registry;
    let use_of = |o: &ObjectInstance| registry.get(&o.template_id).and_then(|t| t.study.clone());
    let archive = location_objects(p.core.location, &state.world).iter().any(|o| use_of(o) == Some(StudyUse::Archive));
    let reader = archive || p.inventory.iter().any(|o| use_of(o) == Some(StudyUse::Reader));
    Devices { archive, reader }
}

fn archive_teaches(def: &SkillDef, rules: &StudyRules) -> bool {
    def.attunement.is_none() && !rules.archive_excludes.contains(&def.group)
}

pub(super) fn cmd_study(args: &str, client_id: u32, state: &mut GameState) -> String {
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    if args.trim().is_empty() {
        return status(p, state);
    }
    let mut words: Vec<&str> = args.split_whitespace().collect();
    let amount = match words.last() {
        Some(w) if words.len() > 2 && w.chars().all(|c| c.is_ascii_digit()) => {
            let n = w.parse::<u64>().unwrap_or(u64::MAX).min(u64::from(u32::MAX)) as u32;
            words.pop();
            Some(n)
        }
        _ => None,
    };
    if words.len() < 2 || amount == Some(0) {
        return "Usage: study <archive|chip> <skill> [insight], for example: study archive botany 10\n".to_string();
    }
    let (source, skill) = (words[0], words[1..].join(" "));
    let rules = &state.skills_cfg.training.study;
    let here = devices(p, state);

    let def = match state.skills_cfg.find(&skill) {
        Found::One(def) => def,
        Found::Several(defs) => {
            let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
            return format!("'{}' could be {}. Type more of the name.\n", escape_player_text(&skill), names.join(", "));
        }
        Found::None => return format!("There is no skill called '{}'.\n", escape_player_text(&skill)),
    };

    let (cost, from) = if source == "archive" {
        if !here.archive {
            return "There is no archive terminal here. Data chips can be read on a datapad.\n".to_string();
        }
        if !archive_teaches(def, rules) {
            return format!("The archive can't teach {}: that comes only from doing it.\n", def.name);
        }
        (rules.general_cost, "the archive".to_string())
    } else {
        let registry = &state.world.object_registry;
        let teaches = |o: &ObjectInstance| match registry.get(&o.template_id).and_then(|t| t.study.as_ref()) {
            Some(StudyUse::Teaches(ids)) => Some(ids.contains(&def.id)),
            _ => None,
        };
        // Among the sources the word names, one that covers the skill first,
        // so "medical" finds the chip, not the medical kit beside it.
        let source_item = p.inventory.iter()
            .filter_map(|o| Some((o, o.match_rank(source, registry)?, teaches(o)?)))
            .min_by_key(|&(_, rank, covers)| (!covers, rank))
            .map(|(o, _, _)| o);
        let Some(tmpl) = source_item.and_then(|o| registry.get(&o.template_id)) else {
            return match best_match(&p.inventory, source, registry).and_then(|i| registry.get(&p.inventory[i].template_id)) {
                Some(t) => format!("There is nothing to study on {}.\n", t.short),
                None    => format!("You aren't carrying any '{source}'. Type 'study' to see what you can study.\n"),
            };
        };
        let Some(StudyUse::Teaches(skills)) = &tmpl.study else { return String::new() };
        let printed = matches!(tmpl.material, crate::world::object::Material::Paper);
        if !here.reader && !printed {
            return format!("You need a datapad, or an archive terminal, to read {}.\n", tmpl.short);
        }
        if !skills.contains(&def.id) {
            return format!("{} doesn't cover {}. It covers {}.\n",
                capitalize(&tmpl.short), def.name, skill_names(skills, state));
        }
        (rules.specialist_cost, tmpl.short.clone())
    };

    let value = p.skills.value(&def.id);
    let ceiling = Tenths(rules.ceiling * 10);
    if p.skills.trend(&def.id) != Trend::Raise {
        return format!("{} is set to {}. Set it to raise first ('skill {} raise').\n",
            def.name, p.skills.trend(&def.id).word(), def.name.to_lowercase());
    }
    if value >= ceiling {
        return format!("Your {} is {value}. Study goes no further than {}; from here only practice and teaching raise it.\n",
            def.name, rules.ceiling);
    }
    let room = (state.skills_cfg.cap * 10).saturating_sub(p.skills.total());
    if room == 0 {
        return format!("Your skills are at the cap of {} points, so study can't add to them.\n", state.skills_cfg.cap);
    }
    if let Some(n) = amount
        && n < cost {
        return format!("{n} Insight is less than one step: each 0.1 of {} from {from} takes {cost}.\n", def.name);
    }
    let budget = amount.unwrap_or(p.study.insight).min(p.study.insight);
    if budget < cost {
        return format!("Studying {} from {from} takes {cost} Insight for each 0.1. You have {}.\n",
            def.name, p.study.insight);
    }
    let tenths = (budget / cost).min(u32::from(ceiling.0 - value.0)).min(room);
    let spent = tenths * cost;
    let name = def.name.clone();
    let id = def.id.clone();
    let p = state.players.get_mut(&client_id).unwrap();
    p.study.insight -= spent;
    let new = Tenths(value.0 + tenths as u16);
    p.skills.set_value(&id, new);
    format!("{{G}}You spend {spent} Insight studying {name} from {from}: {value} to {new}.{{/}} \
             You have {} Insight left.\n", p.study.insight)
}

fn skill_names(ids: &[String], state: &GameState) -> String {
    let names: Vec<&str> = ids.iter()
        .map(|id| state.skills_cfg.skill(id).map_or(id.as_str(), |d| d.name.as_str()))
        .collect();
    names.join(", ")
}

fn status(p: &Player, state: &GameState) -> String {
    let rules = &state.skills_cfg.training.study;
    let registry = &state.world.object_registry;
    let here = devices(p, state);
    let mut out = format!("{{W}}Insight{{/}} {} / {}: one for every {} minutes you are active. Study takes a skill \
                           as far as {}.\n\n", p.study.insight, rules.insight_cap, rules.minutes_per_insight, rules.ceiling);
    if here.archive {
        out.push_str(&format!("An archive terminal is here: any skill except the body and field skills, \
                               {} Insight for each 0.1.\n", rules.general_cost));
    }
    let mut seen = Vec::new();
    for o in &p.inventory {
        let Some(t) = registry.get(&o.template_id) else { continue };
        let Some(StudyUse::Teaches(skills)) = &t.study else { continue };
        if seen.contains(&t.id) {
            continue;
        }
        seen.push(t.id.clone());
        let readable = here.reader || matches!(t.material, crate::world::object::Material::Paper);
        out.push_str(&format!("{}: {}, {} Insight for each 0.1{}.\n", capitalize(&t.short), skill_names(skills, state),
            rules.specialist_cost, if readable { "" } else { " (needs a datapad or a terminal)" }));
    }
    if !here.archive && seen.is_empty() {
        out.push_str("Nothing here to study from. Study at a PERI archive terminal, or from a data chip on a \
                      datapad ('help insight').\n");
    }
    out.push_str("\nType {G}study <archive|chip> <skill> [insight]{/}, for example: study archive botany 10. \
                  Without an amount, as much as you have goes in.\n");
    out
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;

    /// The shipped skills and items, with `insight` banked.
    fn state(insight: u32) -> GameState {
        let mut s = make_state();
        s.skills_cfg = crate::skills::SkillsConfig::load(std::path::Path::new("data/world/skills.json")).unwrap();
        let world = crate::world::loader::load_world(std::path::Path::new("data")).unwrap();
        s.world.object_registry.extend(world.object_registry);
        s.players.get_mut(&CLIENT).unwrap().study.insight = insight;
        s
    }

    fn give(s: &mut GameState, id: &str) {
        s.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new(id));
    }

    fn terminal_here(s: &mut GameState) {
        let start = AreaRef { zone: HexCoord::new(0, 0), area_id: 1 };
        s.world.get_area_mut(start).unwrap().objects.push(ObjectInstance::new("peri_terminal"));
    }

    fn study(s: &mut GameState, args: &str) -> String {
        execute(Command::Study(args.to_string()), CLIENT, s).0
    }

    fn insight(s: &GameState) -> u32 {
        s.players[&CLIENT].study.insight
    }

    #[test]
    fn active_minutes_earn_insight_and_a_full_bank_stops() {
        let mut s = state(0);
        for minute in [1, 1, 2, 3, 3, 3] {
            s.count_minute(CLIENT, minute);
        }
        assert_eq!(s.players[&CLIENT].study, crate::skills::StudyBank { insight: 0, minutes: 3 }, "a minute counts once");
        s.count_minute(CLIENT, 9);
        assert_eq!(insight(&s), 1);
        s.players.get_mut(&CLIENT).unwrap().study.insight = 100;
        for minute in 10..20 {
            s.count_minute(CLIENT, minute);
        }
        assert_eq!(s.players[&CLIENT].study, crate::skills::StudyBank { insight: 100, minutes: 0 }, "nothing builds while full");
    }

    #[test]
    fn repeats_count_once_but_moving_always_counts() {
        let mut s = state(0);
        let minutes = |s: &GameState| s.players[&CLIENT].study.minutes;
        let said = || Activity::Did("Say(\"hello\")".into());
        s.note_activity(CLIENT, 3, said());
        s.note_activity(CLIENT, 4, said());
        assert_eq!(minutes(&s), 1, "the same thing again counts once");
        s.note_activity(CLIENT, 5, Activity::Moved);
        s.note_activity(CLIENT, 6, Activity::Moved);
        assert_eq!(minutes(&s), 3, "walking on and on is real play");
        s.note_activity(CLIENT, 7, said());
        assert_eq!((insight(&s), minutes(&s)), (1, 0), "after a move the same words count again");
    }

    #[test]
    fn execute_counts_what_acts_and_a_move_only_if_the_player_moved() {
        let minutes = |s: &GameState| s.players[&CLIENT].study.minutes;
        let mut s = state(0);
        execute(Command::Look(None), CLIENT, &mut s);
        execute(Command::Score, CLIENT, &mut s);
        execute(Command::Go(crate::world::Direction::Up), CLIENT, &mut s);
        assert_eq!(minutes(&s), 0, "looking, lists and walking into nothing count for nothing");
        execute(Command::Go(crate::world::Direction::North), CLIENT, &mut s);
        assert_eq!(minutes(&s), 1);
        let mut s = state(0);
        execute(Command::Search, CLIENT, &mut s);
        assert_eq!(minutes(&s), 1);
    }

    #[test]
    fn the_archive_teaches_at_the_general_rate_at_a_terminal() {
        let mut s = state(25);
        assert!(study(&mut s, "archive botany 10").contains("no archive terminal here"));
        terminal_here(&mut s);
        let out = study(&mut s, "archive botany 10");
        assert_eq!(out, "{G}You spend 10 Insight studying Botany from the archive: 0.0 to 0.5.{/} You have 15 Insight left.\n");
        let out = study(&mut s, "archive bot");
        assert!(out.contains("spend 14 Insight") && out.contains("0.5 to 1.2") && out.contains("1 Insight left"),
                "an odd point stays unspent: {out}");
        assert!(study(&mut s, "archive athletics").contains("can't teach Athletics"));
        assert!(study(&mut s, "archive field sense").contains("can't teach Field Sense"));
    }

    #[test]
    fn a_chip_needs_a_reader_and_teaches_its_own_skills_at_full_rate() {
        let mut s = state(20);
        give(&mut s, "medical_data_chip");
        assert!(study(&mut s, "medical medicine").contains("need a datapad"));
        give(&mut s, "datapad");
        let out = study(&mut s, "medical medicine 5");
        assert!(out.contains("spend 5 Insight studying Medicine from a medical reference data chip: 0.0 to 0.5"), "{out}");
        assert!(study(&mut s, "medical surgery 5").contains("0.0 to 0.5"), "study opens a skill with no untrained use");
        assert_eq!(s.players[&CLIENT].skills.value("surgery"), Tenths(5));
        let out = study(&mut s, "medical botany");
        assert!(out.contains("doesn't cover Botany. It covers Medicine, Pharmacology, Surgery."), "{out}");
        assert!(study(&mut s, "datapad medicine").contains("nothing to study on a datapad"));
        assert!(study(&mut s, "manual medicine").contains("aren't carrying any 'manual'"));
    }

    #[test]
    fn study_stops_at_the_ceiling_the_cap_and_the_bank() {
        let mut s = state(100);
        terminal_here(&mut s);
        s.players.get_mut(&CLIENT).unwrap().skills.set_value("botany", Tenths(295));
        let out = study(&mut s, "archive botany");
        assert!(out.contains("29.5 to 30.0") && out.contains("spend 10 Insight"), "{out}");
        assert!(study(&mut s, "archive botany").contains("no further than 30"));
        s.players.get_mut(&CLIENT).unwrap().skills.set_trend("cooking", Trend::Lock);
        assert!(study(&mut s, "archive cooking").contains("set to lock"));
        s.players.get_mut(&CLIENT).unwrap().study.insight = 1;
        assert!(study(&mut s, "archive tracking").contains("takes 2 Insight for each 0.1. You have 1."));
        s.players.get_mut(&CLIENT).unwrap().study.insight = 100;
        s.skills_cfg.cap = 30;
        let out = study(&mut s, "archive tracking");
        assert!(out.contains("at the cap of 30 points"), "{out}");
        assert_eq!(insight(&s), 100, "nothing is spent");
    }

    #[test]
    fn study_alone_shows_the_bank_and_the_sources() {
        let mut s = state(7);
        let out = study(&mut s, "");
        assert!(out.contains("Insight{/} 7 / 100") && out.contains("Nothing here to study from"), "{out}");
        give(&mut s, "survival_guide");
        give(&mut s, "medical_data_chip");
        let out = study(&mut s, "");
        assert!(out.contains("Foraging, Navigation, Cooking, 1 Insight for each 0.1.\n"), "paper needs no reader: {out}");
        assert!(out.contains("Surgery, 1 Insight for each 0.1 (needs a datapad or a terminal)"), "{out}");
        terminal_here(&mut s);
        let out = study(&mut s, "");
        assert!(out.contains("An archive terminal is here") && !out.contains("needs a datapad"), "{out}");
    }

    #[test]
    fn the_source_word_finds_the_item_that_teaches() {
        let mut s = state(20);
        for id in ["medical_kit", "research_data_chip", "datapad", "medical_data_chip"] {
            give(&mut s, id);
        }
        let out = study(&mut s, "medical medicine 2");
        assert!(out.contains("from a medical reference data chip"), "not the medical kit: {out}");
        let out = study(&mut s, "chip surgery 2");
        assert!(out.contains("Surgery from a medical reference data chip"), "the chip that covers it: {out}");
        assert!(study(&mut s, "kit medicine").contains("nothing to study on a standard medical kit"));
        give(&mut s, "survival_guide");
        s.players.get_mut(&CLIENT).unwrap().inventory.retain(|o| o.template_id != "datapad");
        assert!(study(&mut s, "guide foraging 2").contains("Foraging from a colonist survival guide"), "paper needs no reader");
    }

    #[test]
    fn amounts_below_one_step_or_too_large_are_handled() {
        let mut s = state(25);
        terminal_here(&mut s);
        assert_eq!(study(&mut s, "archive botany 1"),
                   "1 Insight is less than one step: each 0.1 of Botany from the archive takes 2.\n");
        let out = study(&mut s, "archive botany 99999999999");
        assert!(out.contains("spend 24 Insight"), "{out}");
        assert!(study(&mut s, "archive bows & thrown").contains("takes 2 Insight for each 0.1. You have 1."), "a name with &");
        s.players.get_mut(&CLIENT).unwrap().study.insight = 4;
        assert!(study(&mut s, "archive bows & thrown").contains("Bows & Thrown from the archive: 0.0 to 0.2"));
    }

    #[test]
    fn a_relog_in_the_same_minute_does_not_count_it_twice() {
        let mut s = state(0);
        let minute = unix_ms_now() / 60_000;
        s.count_minute(CLIENT, minute);
        s.remove_player(CLIENT);
        s.add_player(CLIENT, "tester", "Tester", start_loc());
        s.players.get_mut(&CLIENT).unwrap().study = crate::skills::StudyBank { insight: 0, minutes: 1 };
        s.count_minute(CLIENT, minute);
        assert_eq!(s.players[&CLIENT].study.minutes, 1);
    }

    #[test]
    fn score_shows_insight() {
        let mut s = state(42);
        let (out, _) = execute(Command::Score, CLIENT, &mut s);
        assert!(out.contains("Insight{/}     42 / 100"), "{out}");
    }
}
