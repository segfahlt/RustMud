//! `set <player> <attribute> <value>`: an admin changes an online player's
//! stats, skills and vitals. Every change is logged and the player is told.

use super::*;
use crate::roles::Perm;
use crate::skills::{Found, Tenths};
use crate::stats::Ability;

const USAGE: &str = "Usage: set <player> <attribute> <value>\n\
    Attributes: str dex con int wis cha, any skill by name, hp, stamina,\n\
    insight, attunement, exposure, friction, composure.\n";

/// What `set` can change, with the value already checked.
#[derive(Debug, PartialEq)]
enum Change {
    Stat(Ability, u8),
    Skill(String, Tenths),
    Hp(u32),
    Stamina(u32),
    Insight(u32),
    /// Attunement, exposure, friction or composure: 0 to 100.
    Gauge(&'static str, f32),
}

pub fn cmd_set(args: &str, client_id: u32, state: &mut GameState) -> String {
    if !state.can(client_id, Perm::Set) {
        return "Permission denied.\n".to_string();
    }
    let words: Vec<&str> = args.split_whitespace().collect();
    let [target, attr @ .., value] = words.as_slice() else { return USAGE.to_string() };
    if attr.is_empty() {
        return USAGE.to_string();
    }
    let Some(target_id) = state.find_player_by_name(target) else {
        return format!("'{}' is not online.\n", escape_player_text(target));
    };
    let change = match parse_change(&attr.join(" "), value, target_id, state) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let change_kind = match change {
        Change::Skill(..) => Kind::Skill,
        Change::Stat(..)  => Kind::Stat,
        _                 => Kind::Other,
    };
    let (label, old, new) = apply(change, target_id, state);
    let admin = state.players.get(&client_id).map_or(String::new(), |p| p.core.name.clone());
    let name = state.players[&target_id].core.name.clone();
    eprintln!("ADMIN SET: {admin} set {name}'s {label} from {old} to {new}");
    if target_id != client_id {
        state.push_outbox(target_id, format!("{{y}}{admin} has set your {label} to {new}.{{/}}\n"));
    }
    let warning = match change_kind {
        Kind::Skill => skill_cap_warning(target_id, state),
        Kind::Stat  => stat_cap_warning(target_id, state),
        Kind::Other => String::new(),
    };
    format!("{name}'s {label}: {old} -> {new}.\n{warning}")
}

fn parse_change(attr: &str, value: &str, target: u32, state: &GameState) -> Result<Change, String> {
    let p = &state.players[&target];
    let stats = &state.stats_cfg;
    let number = |lo: f64, hi: f64| -> Result<f64, String> {
        match value.parse::<f64>() {
            Ok(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(n),
            _ => Err(format!("{attr} takes a number from {lo} to {hi}.\n")),
        }
    };
    // Exact names only: a prefix such as "const" could be a skill (Construction).
    if let Some(a) = Ability::ALL.into_iter()
        .find(|a| a.short().eq_ignore_ascii_case(attr) || a.name().eq_ignore_ascii_case(attr))
    {
        if p.stats.point_buy_pending {
            return Err(format!("{} has not chosen stats yet ('pointbuy'), which would replace this.\n", p.core.name));
        }
        return Ok(Change::Stat(a, number(1.0, f64::from(stats.stat_max))?.round() as u8));
    }
    let gauge = |name: &'static str| -> Result<Change, String> {
        Ok(Change::Gauge(name, ((number(0.0, 100.0)? * 10.0).round() / 10.0) as f32))
    };
    match attr {
        "hp" | "health" => return Ok(Change::Hp(number(1.0, f64::from(p.max_hp(stats)))?.round() as u32)),
        "stamina" | "sp" => return Ok(Change::Stamina(number(0.0, f64::from(p.max_stamina(stats)))?.round() as u32)),
        "insight" => {
            let cap = state.skills_cfg.training.study.insight_cap;
            return Ok(Change::Insight(number(0.0, f64::from(cap))?.round() as u32));
        }
        "attunement" => return gauge("attunement"),
        "exposure"   => return gauge("exposure"),
        "friction"   => return gauge("friction"),
        "composure"  => return gauge("composure"),
        _ => {}
    }
    match state.skills_cfg.find(attr) {
        Found::One(def) => Ok(Change::Skill(def.id.clone(), Tenths((number(0.0, 100.0)? * 10.0).round() as u16))),
        Found::Several(defs) => {
            let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
            Err(format!("'{}' could be {}. Type more of the name.\n", escape_player_text(attr), names.join(", ")))
        }
        Found::None => Err(format!("There is no attribute or skill called '{}'.\n{USAGE}", escape_player_text(attr))),
    }
}

/// Makes the change; returns what changed, its old value and its new one.
fn apply(change: Change, target: u32, state: &mut GameState) -> (String, String, String) {
    let skill_name = |id: &str| state.skills_cfg.skill(id).map_or(id.to_string(), |d| d.name.clone());
    let label = match &change {
        Change::Stat(a, _)     => a.short().to_uppercase(),
        Change::Skill(id, _)   => skill_name(id),
        Change::Hp(_)          => "hit points".to_string(),
        Change::Stamina(_)     => "stamina".to_string(),
        Change::Insight(_)     => "Insight".to_string(),
        Change::Gauge(name, _) => name.to_string(),
    };
    let cfg = &state.stats_cfg;
    let p = state.players.get_mut(&target).expect("checked online");
    let (old, new) = match change {
        Change::Stat(a, v) => {
            let old = p.stats.abilities.get(a);
            let (old_hp, old_sp) = (p.max_hp(cfg), p.max_stamina(cfg));
            p.stats.abilities.set(a, v);
            refit_vitals(p, cfg, old_hp, old_sp);
            (old.to_string(), v.to_string())
        }
        Change::Skill(id, v) => {
            let old = p.skills.value(&id);
            let (old_hp, old_sp) = (p.max_hp(cfg), p.max_stamina(cfg));
            p.skills.set_value(&id, v);
            refit_vitals(p, cfg, old_hp, old_sp);
            (old.to_string(), v.to_string())
        }
        Change::Hp(v) => (std::mem::replace(&mut p.core.health, v).to_string(), v.to_string()),
        Change::Stamina(v) => (std::mem::replace(&mut p.stats.stamina, v).to_string(), v.to_string()),
        Change::Insight(v) => (std::mem::replace(&mut p.study.insight, v).to_string(), v.to_string()),
        Change::Gauge(name, v) => {
            let field = match name {
                "attunement" => &mut p.stats.attunement,
                "exposure"   => &mut p.stats.exposure,
                "friction"   => &mut p.stats.friction,
                _            => &mut p.stats.composure,
            };
            (format!("{:.1}", std::mem::replace(field, v)), format!("{v:.1}"))
        }
    };
    (label, old, new)
}

/// After a change to what the maximums depend on, the maximums follow and the
/// current values move by the same amount, never past the new maximum.
fn refit_vitals(p: &mut crate::mob::player::Player, cfg: &crate::stats::StatsConfig, old_hp: u32, old_sp: u32) {
    let (hp, sp) = (p.max_hp(cfg), p.max_stamina(cfg));
    p.core.max_health = hp;
    p.core.health = (p.core.health + hp.saturating_sub(old_hp)).min(hp).max(1);
    p.stats.stamina = (p.stats.stamina + sp.saturating_sub(old_sp)).min(sp);
}

enum Kind { Skill, Stat, Other }

fn skill_cap_warning(target: u32, state: &GameState) -> String {
    let total = state.players[&target].skills.total();
    let cap = state.skills_cfg.cap * 10;
    if total >= cap {
        format!("Their skills now total {:.1}, at or over the {} cap: practice will not raise them until some give way.\n",
            f64::from(total) / 10.0, state.skills_cfg.cap)
    } else {
        String::new()
    }
}

fn stat_cap_warning(target: u32, state: &GameState) -> String {
    let total = state.players[&target].stats.abilities.total();
    let cap = state.stats_cfg.total_max;
    if total >= cap {
        format!("Their stats now total {total}, at or over the {cap} cap: stats will not grow until one gives way.\n")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;

    const ASH: u32 = 1;

    fn state() -> GameState {
        let mut s = make_state();
        s.skills_cfg = crate::skills::SkillsConfig::load(std::path::Path::new("data/world/skills.json")).unwrap();
        s.stats_cfg = crate::stats::StatsConfig::load(std::path::Path::new("data/world/stats.json")).unwrap();
        s.add_player(ASH, "ash", "Ash", start_loc());
        let cfg = s.stats_cfg.clone();
        let p = s.players.get_mut(&ASH).unwrap();
        p.stats.abilities = crate::stats::Abilities::all(10);
        p.core.max_health = p.max_hp(&cfg);
        p.core.health = p.core.max_health;
        s
    }

    fn set(s: &mut GameState, args: &str) -> String {
        s.players.get_mut(&CLIENT).unwrap().roles = ["admin".to_string()].into();
        cmd_set(args, CLIENT, s)
    }

    #[test]
    fn only_those_allowed() {
        let mut s = state();
        s.players.get_mut(&CLIENT).unwrap().roles = ["builder".to_string()].into();
        assert_eq!(cmd_set("ash medicine 60", CLIENT, &mut s), "Permission denied.\n");
        assert_eq!(s.players[&ASH].skills.value("medicine"), Tenths(0));
    }

    #[test]
    fn sets_a_skill_by_name_and_tells_the_player() {
        let mut s = state();
        assert_eq!(set(&mut s, "ash medicine 60"), "Ash's Medicine: 0.0 -> 60.0.\n");
        assert_eq!(s.players[&ASH].skills.value("medicine"), Tenths(600));
        let told: String = s.take_outbox().into_iter().filter(|(id, _)| *id == ASH).map(|(_, t)| t).collect();
        assert!(told.contains("Tester has set your Medicine to 60.0."), "{told}");
        assert_eq!(set(&mut s, "ash bows & thrown 12.5"), "Ash's Bows & Thrown: 0.0 -> 12.5.\n");
        assert_eq!(set(&mut s, "ash medicine 0"), "Ash's Medicine: 60.0 -> 0.0.\n");
        assert!(!s.players[&ASH].skills.has("medicine"), "a skill set back to 0 leaves no entry");
        execute(Command::Skill { name: "medicine".into(), trend: crate::stats::Trend::Lock }, ASH, &mut s);
        set(&mut s, "ash medicine 0");
        assert!(s.players[&ASH].skills.has("medicine"), "a locked skill keeps its entry");
    }

    #[test]
    fn stats_and_conditioning_move_the_maximums() {
        let mut s = state();
        let before = s.players[&ASH].core.max_health;
        assert_eq!(set(&mut s, "ash con 16"), "Ash's CON: 10 -> 16.\n");
        let p = &s.players[&ASH];
        assert!(p.core.max_health > before && p.core.health == p.core.max_health, "{} of {}", p.core.health, p.core.max_health);
        let before = s.players[&ASH].core.max_health;
        set(&mut s, "ash conditioning 40");
        assert!(s.players[&ASH].core.max_health > before);
    }

    #[test]
    fn vitals_insight_and_gauges() {
        let mut s = state();
        assert_eq!(set(&mut s, "ash hp 5"), format!("Ash's hit points: {} -> 5.\n", s.players[&ASH].core.max_health));
        assert_eq!(set(&mut s, "ash insight 40"), "Ash's Insight: 0 -> 40.\n");
        assert_eq!(set(&mut s, "ash attunement 39.96"), "Ash's attunement: 0.0 -> 40.0.\n");
        assert_eq!(s.players[&ASH].stats.attunement, 40.0, "stored as shown");
    }

    #[test]
    fn refusals() {
        let mut s = state();
        assert_eq!(set(&mut s, "ash"), USAGE);
        assert_eq!(set(&mut s, "ash medicine"), USAGE);
        assert_eq!(set(&mut s, "nobody medicine 5"), "'nobody' is not online.\n");
        assert_eq!(set(&mut s, "ash medicine 101"), "medicine takes a number from 0 to 100.\n");
        assert_eq!(set(&mut s, "ash str 0"), "str takes a number from 1 to 20.\n");
        assert_eq!(set(&mut s, "ash hp 0"), format!("hp takes a number from 1 to {}.\n", s.players[&ASH].core.max_health));
        assert!(set(&mut s, "ash juggling 5").starts_with("There is no attribute or skill called 'juggling'."));
        assert_eq!(set(&mut s, "ash medicine nan"), "medicine takes a number from 0 to 100.\n");
    }

    #[test]
    fn going_over_the_skill_cap_is_allowed_but_reported() {
        let mut s = state();
        for skill in ["medicine", "surgery", "botany", "mechanics", "electronics", "systems", "navigation"] {
            set(&mut s, &format!("ash {skill} 100"));
        }
        let out = set(&mut s, "ash research 50");
        assert!(out.contains("Their skills now total 750.0, at or over the 700 cap"), "{out}");
        let hp = s.players[&ASH].core.health;
        assert_eq!(set(&mut s, "ash hp 20"), format!("Ash's hit points: {hp} -> 20.\n"), "no cap warning on other changes");
    }

    #[test]
    fn stat_prefixes_are_not_stats() {
        let mut s = state();
        assert_eq!(set(&mut s, "ash const 15"), "Ash's Construction: 0.0 -> 15.0.\n");
        assert_eq!(set(&mut s, "ash constitution 12"), "Ash's CON: 10 -> 12.\n");
        assert_eq!(s.players[&ASH].stats.abilities.con, 12);
    }

    #[test]
    fn stats_wait_for_point_buy_and_warn_at_the_total() {
        let mut s = state();
        s.players.get_mut(&ASH).unwrap().stats.point_buy_pending = true;
        assert!(set(&mut s, "ash str 14").starts_with("Ash has not chosen stats yet"));
        s.players.get_mut(&ASH).unwrap().stats.point_buy_pending = false;
        for stat in ["str", "dex", "con", "int"] {
            set(&mut s, &format!("ash {stat} 20"));
        }
        let out = set(&mut s, "ash wis 10");
        assert!(out.contains("Their stats now total 100, at or over the 90 cap"), "{out}");
    }
}
