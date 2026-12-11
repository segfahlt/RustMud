use super::*;
use crate::skills::{Found, SkillDef};
use crate::stats::Trend;

impl GameState {
    /// Skills at login, once the profession is known. A new character, or one
    /// saved before skills existed, gets the profession's starting skills;
    /// returns true when an existing character was given them.
    pub fn restore_skills(&mut self, client_id: u32, saved: Option<&CharacterSave>) -> bool {
        let cfg = &self.skills_cfg;
        let Some(p) = self.players.get_mut(&client_id) else { return false };
        p.study = saved.map(|cs| cs.study).unwrap_or_default();
        p.taught = saved.map(|cs| cs.taught.clone()).unwrap_or_default();
        match saved.and_then(|cs| cs.skills.clone()) {
            Some(mut skills) => {
                p.unknown_skills = skills.split_unknown(|id| cfg.skill(id).is_some());
                for id in p.unknown_skills.ids() {
                    eprintln!("Kept unknown skill '{id}' aside in {}'s save", p.character_id);
                }
                p.skills = skills;
                false
            }
            None => {
                p.skills = cfg.starting(p.profession.as_deref());
                saved.is_some() && !p.skills.is_empty()
            }
        }
    }
}

fn skill_line(def: &SkillDef, p: &Player, state: &GameState) -> String {
    let value = p.skills.value(&def.id);
    format!("  {:<20}{:>6}  {:<11} {}\n",
        def.name, value, state.skills_cfg.rank(value), p.skills.trend(&def.id).symbol())
}

pub(super) fn cmd_skills(filter: Option<&str>, client_id: u32, state: &GameState) -> String {
    let cfg = &state.skills_cfg;
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let filter = filter.map(str::to_lowercase);
    let mut scope = "";
    let wanted: Box<dyn Fn(&SkillDef) -> bool> = match filter.as_deref() {
        None => Box::new(|s| p.skills.has(&s.id)),
        Some("all") => Box::new(|_| true),
        Some(f) => {
            let choices: Vec<(&crate::skills::Named, bool)> = cfg.groups.iter().map(|g| (g, true))
                .chain(cfg.eras.iter().map(|e| (e, false)))
                .collect();
            let exact: Vec<_> = choices.iter().filter(|(n, _)| n.id == f || n.name.to_lowercase() == f).collect();
            let hits: Vec<_> = if exact.is_empty() && f.len() >= 2 {
                choices.iter()
                    .filter(|(n, _)| n.id.starts_with(f) || n.name.to_lowercase().starts_with(f))
                    .collect()
            } else {
                exact
            };
            match hits.as_slice() {
                [(n, is_group)] => {
                    scope = &n.name;
                    let id = n.id.clone();
                    if *is_group { Box::new(move |s| s.group == id) } else { Box::new(move |s| s.era == id) }
                }
                [] => return format!("There is no skill group or era called '{}'. 'help skills' lists them.\n",
                    escape_player_text(f)),
                several => {
                    let names: Vec<&str> = several.iter().map(|(n, _)| n.name.as_str()).collect();
                    return format!("Which: {}?\n", names.join(", "));
                }
            }
        }
    };
    let mut out = format!("{{c}}{:<22}{:>6}  {:<11} {}{{/}}\n", "Skill", "Value", "Rank", "Dir");
    let mut shown = 0;
    for group in &cfg.groups {
        let mut skills: Vec<&SkillDef> = cfg.skills.iter().filter(|s| s.group == group.id && wanted(s)).collect();
        if skills.is_empty() {
            continue;
        }
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        out.push_str(&format!("{{W}}{}{{/}}\n", group.name));
        for s in skills {
            out.push_str(&skill_line(s, p, state));
            shown += 1;
        }
    }
    if shown == 0 {
        out = if filter.is_none() {
            "You have not trained any skills yet.\n".to_string()
        } else {
            format!("There are no skills in {scope}.\n")
        };
    } else {
        let total = crate::skills::Tenths(p.skills.total().min(u32::from(u16::MAX)) as u16);
        out.push_str(&format!("{}\n{:<22}{:>6} / {}\n", "-".repeat(44), "Total", total, cfg.cap));
    }
    if filter.is_none() {
        out.push_str("\nType 'skills all' for every skill you could learn, or 'skills <group>' for one\ngroup. 'help skills' lists the groups.\n");
    }
    out
}

pub(super) fn cmd_skill(name: &str, trend: Trend, client_id: u32, state: &mut GameState) -> String {
    let def = match state.skills_cfg.find(name) {
        Found::One(def) => def,
        Found::Several(defs) => {
            let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
            return format!("Which skill: {}?\n", names.join(", "));
        }
        Found::None => return format!("There is no skill called '{}'. Type 'skills all' to see them.\n",
            escape_player_text(name)),
    };
    let (id, skill_name) = (def.id.clone(), def.name.clone());
    let Some(p) = state.players.get_mut(&client_id) else { return String::new() };
    p.skills.set_trend(&id, trend);
    let what = match trend {
        Trend::Raise => "may now rise",
        Trend::Lower => "will now give up points to raising skills once your total is at the cap",
        Trend::Lock  => "will now stay as it is",
    };
    format!("{skill_name} {what}.\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;
    use crate::skills::Tenths;

    fn state() -> GameState {
        let mut s = make_state();
        s.skills_cfg = crate::skills::test_support::config();
        s.players.get_mut(&CLIENT).unwrap().profession = Some("military".into());
        s.restore_skills(CLIENT, None);
        s
    }

    fn run(state: &mut GameState, input: &str) -> String {
        let cmd = crate::commands::parse(input).unwrap();
        crate::color::colorize(&execute(cmd, CLIENT, state).0, false)
    }

    #[test]
    fn a_new_character_gets_the_starting_skills_quietly() {
        let s = state();
        assert_eq!(s.players[&CLIENT].skills.value("firearms"), Tenths(300));
    }

    #[test]
    fn an_old_save_gets_starting_skills_and_a_kept_save_keeps_its_own() {
        let mut s = state();
        let mut cs = s.snapshot_character(CLIENT).unwrap();
        cs.skills = None;
        assert!(s.restore_skills(CLIENT, Some(&cs)), "an existing character is told");
        assert_eq!(s.players[&CLIENT].skills.value("melee"), Tenths(200));

        s.players.get_mut(&CLIENT).unwrap().skills.set_value("melee", Tenths(215));
        let cs = s.snapshot_character(CLIENT).unwrap();
        let mut fresh = state();
        assert!(!fresh.restore_skills(CLIENT, Some(&cs)));
        assert_eq!(fresh.players[&CLIENT].skills.value("melee"), Tenths(215));
    }

    #[test]
    fn skills_lists_trained_skills_by_group_with_the_total() {
        let mut s = state();
        let out = run(&mut s, "skills");
        assert!(out.contains("Combat\n  Firearms              30.0  Competent   ▲\n  Melee"), "{out}");
        assert!(!out.contains("Fabrication") && !out.contains("Technical"), "untrained skills are hidden: {out}");
        assert!(out.contains("Total                   50.0 / 700"), "{out}");
        assert!(out.contains("skills all"), "{out}");
        assert!(out.lines().all(|l| l.chars().count() <= 80), "{out}");
    }

    #[test]
    fn skills_by_group_era_or_all_include_untrained_skills() {
        let mut s = state();
        let out = run(&mut s, "skills technical");
        assert!(out.contains("Fabrication            0.0  Untrained   ▲") && !out.contains("Melee"), "{out}");
        let out = run(&mut s, "skills industry");
        assert!(out.contains("Heavy Equipment") && !out.contains("Firearms"), "{out}");
        let out = run(&mut s, "skills all");
        assert_eq!(out.lines().filter(|l| l.starts_with("  ")).count(), 5, "every skill: {out}");
        assert!(run(&mut s, "skills dancing").contains("no skill group or era called 'dancing'"));
    }

    #[test]
    fn groups_and_eras_match_by_the_start_of_the_name() {
        let mut s = state();
        assert!(run(&mut s, "skills tech").contains("Fabrication"));
        assert!(run(&mut s, "skills indus").contains("Heavy Equipment"));
        assert!(run(&mut s, "skills c").contains("no skill group or era called 'c'"), "one letter is too few");
        s.skills_cfg.groups.push(crate::skills::Named { id: "subterfuge".into(), name: "Subterfuge".into() });
        assert_eq!(run(&mut s, "skills su"), "Which: Subterfuge, Survival?\n");
        assert_eq!(run(&mut s, "skills subterfuge"), "There are no skills in Subterfuge.\n");
        assert!(run(&mut s, "skill {r}x lock").contains("called '{r}x'"), "typed text shows as typed");
    }

    #[test]
    fn a_locked_untrained_skill_shows_in_the_plain_list() {
        let mut s = state();
        run(&mut s, "skill fab lock");
        assert!(run(&mut s, "skills").contains("Fabrication            0.0  Untrained   ●"));
    }

    #[test]
    fn unknown_saved_skills_are_out_of_play_but_kept_in_the_save() {
        let mut s = state();
        s.players.get_mut(&CLIENT).unwrap().skills.set_value("juggling", Tenths(300));
        let cs = s.snapshot_character(CLIENT).unwrap();
        let mut fresh = state();
        fresh.restore_skills(CLIENT, Some(&cs));
        let p = &fresh.players[&CLIENT];
        assert!(!p.skills.has("juggling"));
        assert_eq!(p.skills.total(), 500, "an unknown skill counts toward nothing");

        let saved = fresh.snapshot_character(CLIENT).unwrap().skills.unwrap();
        assert_eq!(saved.value("juggling"), Tenths(300), "a later save still has it");
        assert_eq!(saved.value("melee"), Tenths(200));
    }

    #[test]
    fn skills_with_nothing_trained_says_so() {
        let mut s = state();
        s.players.get_mut(&CLIENT).unwrap().skills = Default::default();
        assert!(run(&mut s, "skills").contains("not trained any skills"));
    }

    #[test]
    fn skill_sets_a_direction_that_skills_shows_and_saving_keeps() {
        let mut s = state();
        assert_eq!(run(&mut s, "skill fire lock"), "Firearms will now stay as it is.\n");
        assert!(run(&mut s, "skills").contains("Firearms              30.0  Competent   ●"));
        assert_eq!(run(&mut s, "skill heavy equipment lower"),
            "Heavy Equipment will now give up points to raising skills once your total is at the cap.\n");
        let cs = s.snapshot_character(CLIENT).unwrap().skills.unwrap();
        assert_eq!((cs.trend("firearms"), cs.trend("heavy_equipment")), (Trend::Lock, Trend::Lower));
    }

    #[test]
    fn gmcp_answers_groups_a_group_and_one_skill() {
        let mut s = state();
        gmcp(&mut s);
        s.gmcp_request(CLIENT, "Char.Skills.Get", "{}");
        s.gmcp_request(CLIENT, "Char.Skills.Get", r#"{"group": "combat"}"#);
        s.gmcp_request(CLIENT, "Char.Skills.Get", r#"{"group": "Combat", "name": "Firearms"}"#);
        s.gmcp_request(CLIENT, "Char.Skills.Get", r#"{"group": "magic"}"#);
        let sent = gmcp(&mut s);
        assert_eq!(*named(&sent, CLIENT, "Char.Skills.Groups")[0], serde_json::json!([
            { "name": "Combat", "rank": "Competent" }, { "name": "Technical", "rank": "Untrained" }]));
        assert_eq!(*named(&sent, CLIENT, "Char.Skills.List")[0], serde_json::json!({
            "group": "Combat", "list": ["Firearms", "Melee"], "descs": ["Earth guns", "Knives and batons"] }));
        assert_eq!(named(&sent, CLIENT, "Char.Skills.Info")[0]["info"], "Firearms: 30.0 (Competent). Earth guns.");
        assert_eq!(named(&sent, CLIENT, "Char.Skills.List").len(), 1, "an unknown group gets no answer");
    }

    #[test]
    fn skill_reports_unknown_and_ambiguous_names() {
        let mut s = state();
        assert!(run(&mut s, "skill juggling lock").contains("no skill called 'juggling'"));
        assert!(run(&mut s, "skill f lock").starts_with("Which skill: "));
    }
}
