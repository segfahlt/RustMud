//! `learn`: spend Insight to learn from a teacher in the world (an NPC,
//! object/fixture, or creature carrying a `teaches` block). Shares the daily
//! teaching limit with player-to-player `teach`. See `design/skills.md`.

use super::*;
use crate::game::teaching::today;
use crate::skills::{Found, Teaches, Tenths};
use crate::stats::Trend;

struct WorldTeacher<'a> {
    name:    String,
    teaches: &'a Teaches,
    rank:    Option<u8>,
}

fn teachers_here<'a>(loc: PlayerLocation, state: &'a GameState, query: Option<&str>) -> Vec<WorldTeacher<'a>> {
    let mut out = Vec::new();
    // NPCs here
    for npc in state.npcs.iter().filter(|n| n.location == loc) {
        let Some(tmpl) = state.world.npc_templates.get(&npc.id) else { continue };
        let Some(teaches) = tmpl.teaches.as_ref() else { continue };
        let rank = query.and_then(|q| tmpl.match_rank(q));
        if query.is_none() || rank.is_some() {
            out.push(WorldTeacher { name: tmpl.short.clone(), teaches, rank });
        }
    }
    // Objects / fixtures here
    let registry = &state.world.object_registry;
    for obj in location_objects(loc, &state.world) {
        let Some(tmpl) = registry.get(&obj.template_id) else { continue };
        let Some(teaches) = tmpl.teaches.as_ref() else { continue };
        let rank = query.and_then(|q| obj.match_rank(q, registry));
        if query.is_none() || rank.is_some() {
            out.push(WorldTeacher { name: tmpl.short.clone(), teaches, rank });
        }
    }
    // Creatures here
    for mob in state.monsters.values().filter(|m| m.core.location == loc) {
        let Some(tmpl) = state.world.mob_registry.get(&mob.template_id) else { continue };
        let Some(teaches) = tmpl.teaches.as_ref() else { continue };
        let rank = query.and_then(|q| tmpl.matches_name(q).then_some(1));
        if query.is_none() || rank.is_some() {
            out.push(WorldTeacher { name: tmpl.short.clone(), teaches, rank });
        }
    }
    if query.is_some() {
        out.sort_by_key(|t| t.rank.unwrap_or(u8::MAX));
    }
    out
}

pub(super) fn cmd_learn(args: &str, client_id: u32, state: &mut GameState) -> String {
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return list_here(p, state);
    }
    let Some((skill_raw, rest)) = trimmed.split_once(" from ") else {
        return "Usage: learn [<skill> from <teacher> [insight]]\n".to_string();
    };
    let skill_raw = skill_raw.trim();
    let mut words: Vec<&str> = rest.split_whitespace().collect();
    let amount = match words.last() {
        Some(w) if words.len() > 1 && w.chars().all(|c| c.is_ascii_digit()) => {
            let n = w.parse::<u64>().unwrap_or(u64::MAX).min(u64::from(u32::MAX)) as u32;
            words.pop();
            Some(n)
        }
        _ => None,
    };
    let teacher_query = words.join(" ");
    if skill_raw.is_empty() || teacher_query.is_empty() || amount == Some(0) {
        return "Usage: learn <skill> from <teacher> [insight], for example: learn cooking from fatima 10\n".to_string();
    }

    let def = match state.skills_cfg.find(skill_raw) {
        Found::One(def) => def,
        Found::Several(defs) => {
            let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
            return format!("'{}' could be {}. Type more of the name.\n", escape_player_text(skill_raw), names.join(", "));
        }
        Found::None => return format!("There is no skill called '{}'.\n", escape_player_text(skill_raw)),
    };

    let matches = teachers_here(p.core.location, state, Some(&teacher_query));
    let Some(teacher) = matches.first() else {
        return format!("There is no teacher called '{}' here. Type 'learn' to see who teaches here.\n",
            escape_player_text(&teacher_query));
    };

    if let Some(needed) = teacher.teaches.needs.as_ref().and_then(|n| n.attunement.as_deref())
        && !super::training::stage_reached(p, needed, &state.stats_cfg)
    {
        return format!("{} cannot teach you yet: it requires {} Attunement.\n", teacher.name, needed);
    }
    let Some(&teacher_val) = teacher.teaches.skills.get(&def.id) else {
        let offered: Vec<&str> = teacher.teaches.skills.keys()
            .map(|id| state.skills_cfg.skill(id).map_or(id.as_str(), |d| d.name.as_str()))
            .collect();
        return format!("{} does not teach {}. They teach: {}.\n", teacher.name, def.name, offered.join(", "));
    };
    if let Some(needed) = def.attunement.as_deref()
        && !super::training::stage_reached(p, needed, &state.stats_cfg)
    {
        return format!("You cannot learn {} yet: it requires {} Attunement.\n", def.name, needed);
    }

    let teaching_rules = &state.skills_cfg.training.teaching;
    let study_rules = &state.skills_cfg.training.study;
    let cost = study_rules.specialist_cost;
    let ceiling = Tenths((teacher_val.saturating_sub(u32::from(teaching_rules.below_teacher)) * 10).min(1000) as u16);
    let value = p.skills.value(&def.id);

    if p.skills.trend(&def.id) != Trend::Raise {
        return format!("{} is set to {}. Set it to raise first ('skill {} raise').\n",
            def.name, p.skills.trend(&def.id).word(), def.name.to_lowercase());
    }
    if value >= ceiling {
        return format!("{} can only take your {} up to {}. You have {value}.\n",
            teacher.name, def.name, Tenths(ceiling.0));
    }
    let day = today();
    let daily_limit = teaching_rules.daily_tenths();
    let daily_used = p.taught.today(&def.id, day);
    if daily_used >= daily_limit {
        return format!("You have learned all the {} a teacher can add today.\n", def.name);
    }
    let daily_left = u32::from(daily_limit - daily_used);
    let room = (state.skills_cfg.cap * 10).saturating_sub(p.skills.total());
    if room == 0 {
        return format!("Your skills are at the cap of {} points, so learning can't add to them.\n", state.skills_cfg.cap);
    }
    if let Some(n) = amount
        && n < cost
    {
        return format!("{n} Insight is less than one step: each 0.1 of {} takes {cost}.\n", def.name);
    }
    let budget = amount.unwrap_or(p.study.insight).min(p.study.insight);
    if budget < cost {
        return format!("Learning {} from {} takes {cost} Insight for each 0.1. You have {}.\n",
            def.name, teacher.name, p.study.insight);
    }

    let tenths = (budget / cost)
        .min(u32::from(ceiling.0 - value.0))
        .min(daily_left)
        .min(room);
    let spent = tenths * cost;
    let skill_id = def.id.clone();
    let skill_name = def.name.clone();
    let teacher_name = teacher.name.clone();

    let p = state.players.get_mut(&client_id).unwrap();
    p.study.insight -= spent;
    let new_val = Tenths(value.0 + tenths as u16);
    p.skills.set_value(&skill_id, new_val);
    let used_now = p.taught.add_tenths(&skill_id, day, tenths as u16);
    let mut msg = format!("{{G}}You spend {spent} Insight learning {skill_name} from {teacher_name}: {value} to {new_val}.{{/}} \
                           You have {} Insight left.", p.study.insight);
    if used_now >= daily_limit {
        msg.push_str(&format!(" That is all a teacher can add to your {skill_name} today."));
    }
    msg.push('\n');
    msg
}

fn list_here(p: &Player, state: &GameState) -> String {
    let teaching_rules = &state.skills_cfg.training.teaching;
    let study_rules = &state.skills_cfg.training.study;
    let found = teachers_here(p.core.location, state, None);
    let mut out = format!("{{W}}Insight{{/}} {} / {} ({} per 0.1 from a teacher here).\n",
        p.study.insight, study_rules.insight_cap, study_rules.specialist_cost);
    if found.is_empty() {
        out.push_str("Nobody and nothing here teaches skills.\n");
        return out;
    }
    out.push('\n');
    for t in found {
        let gate = t.teaches.needs.as_ref().and_then(|n| n.attunement.as_deref())
            .map_or(String::new(), |s| {
                if super::training::stage_reached(p, s, &state.stats_cfg) {
                    String::new()
                } else {
                    format!(" {{K}}(needs {s} Attunement){{/}}")
                }
            });
        out.push_str(&format!("{{C}}{}{{/}}{gate}:\n", t.name));
        for (skill_id, &val) in &t.teaches.skills {
            let name = state.skills_cfg.skill(skill_id).map_or(skill_id.as_str(), |d| d.name.as_str());
            let ceiling = Tenths((val.saturating_sub(u32::from(teaching_rules.below_teacher)) * 10).min(1000) as u16);
            let cur = p.skills.value(skill_id);
            out.push_str(&format!("  {name:<20} {cur} / {ceiling}\n"));
        }
    }
    out.push_str("\nUse: learn <skill> from <teacher> [insight]\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;
    use crate::skills::TeacherNeeds;
    use crate::world::npc_template::NpcTemplate;

    fn state_with_teacher(skills: &[(&str, u32)], needs: Option<&str>) -> GameState {
        let mut s = make_state();
        s.skills_cfg = crate::skills::SkillsConfig::load(std::path::Path::new("data/world/skills.json")).unwrap();
        let teaches = Teaches {
            skills: skills.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            needs: needs.map(|a| TeacherNeeds { attunement: Some(a.to_string()) }),
        };
        let npc: NpcTemplate = serde_json::from_value(serde_json::json!({
            "id": "fatima", "name": "Fatima", "names": ["fatima", "cook"],
            "short": "Cook Fatima", "room_look": "Cook Fatima is here.",
            "description": "A cook.", "home_room": ROOM_ID,
            "greeting": "Hi.", "fallback": "Hmm.",
        })).unwrap();
        let mut npc = npc;
        npc.teaches = Some(teaches);
        s.world.npc_templates.insert("fatima".into(), npc);
        s.npcs.push(crate::npcs::NpcInstance {
            id: "fatima".into(),
            location: start_loc(),
            equipment: Default::default(),
        });
        s.players.get_mut(&CLIENT).unwrap().study.insight = 50;
        s
    }

    #[test]
    fn list_shows_teachers_and_ceilings() {
        let mut s = state_with_teacher(&[("cooking", 75)], None);
        let out = execute(Command::Learn(String::new()), CLIENT, &mut s).0;
        assert!(out.contains("Cook Fatima") && out.contains("Cooking") && out.contains("0.0 / 45.0"), "{out}");
    }

    #[test]
    fn learn_spends_insight_respects_daily_cap_and_ceiling() {
        let mut s = state_with_teacher(&[("cooking", 35)], None);
        // Ceiling = 35 - 30 = 5.0; daily limit = 1.0 (10 tenths)
        let out = execute(Command::Learn("cooking from fatima 6".into()), CLIENT, &mut s).0;
        assert!(out.contains("0.0 to 0.6") && out.contains("44 Insight left"), "{out}");
        assert_eq!(s.players[&CLIENT].taught.today("cooking", today()), 6);
        // Asking for 10 more only spends 4 because of the 1.0/day limit.
        let out2 = execute(Command::Learn("cooking from fatima 10".into()), CLIENT, &mut s).0;
        assert!(out2.contains("0.6 to 1.0") && out2.contains("all a teacher can add"), "{out2}");
        assert_eq!(s.players[&CLIENT].study.insight, 40);
        // Further attempts today are refused.
        let out3 = execute(Command::Learn("cooking from fatima".into()), CLIENT, &mut s).0;
        assert!(out3.contains("learned all the Cooking a teacher can add today"), "{out3}");
        // Ceiling check: at 5.0 already, refused even on a fresh skill day.
        s.players.get_mut(&CLIENT).unwrap().skills.set_value("cooking", Tenths(50));
        s.players.get_mut(&CLIENT).unwrap().taught = Default::default();
        let out4 = execute(Command::Learn("cooking from fatima".into()), CLIENT, &mut s).0;
        assert!(out4.contains("up to 5.0"), "{out4}");
    }

    #[test]
    fn learn_checks_attunement_gate_on_teacher_and_skill() {
        let mut s = state_with_teacher(&[("field_sense", 60)], Some("developed"));
        let out = execute(Command::Learn("field sense from fatima".into()), CLIENT, &mut s).0;
        assert!(out.contains("requires developed Attunement"), "{out}");
        s.players.get_mut(&CLIENT).unwrap().stats.attunement = 40.0;
        let out2 = execute(Command::Learn("field sense from fatima 5".into()), CLIENT, &mut s).0;
        assert!(out2.contains("0.0 to 0.5"), "{out2}");
    }

    #[test]
    fn learn_refuses_unknown_teacher_or_wrong_skill_or_lower_trend() {
        let mut s = state_with_teacher(&[("cooking", 75)], None);
        assert!(execute(Command::Learn("cooking from nobody".into()), CLIENT, &mut s).0.contains("no teacher called"));
        assert!(execute(Command::Learn("medicine from fatima".into()), CLIENT, &mut s).0.contains("does not teach Medicine"));
        s.players.get_mut(&CLIENT).unwrap().skills.set_trend("cooking", Trend::Lock);
        assert!(execute(Command::Learn("cooking from fatima".into()), CLIENT, &mut s).0.contains("set to lock"));
    }
}
