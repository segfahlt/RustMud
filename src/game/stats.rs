use super::*;
use crate::stats::{modifier, Abilities, Ability, CharacterStats, PointBuy, SheetResult, Trend};

/// `health` of `old_max` as the same share of `new_max`; someone alive stays alive.
fn rescale(health: u32, old_max: u32, new_max: u32) -> u32 {
    if old_max == 0 {
        return new_max;
    }
    let scaled = (u64::from(health) * u64::from(new_max) / u64::from(old_max)) as u32;
    scaled.max(u32::from(health > 0)).min(new_max)
}

impl GameState {
    /// Stats and vitals at login, once the profession is known. A character
    /// saved before stats existed gets the legacy stats and is offered a
    /// one-time point-buy, with health kept at the same share of the new maximum.
    pub fn restore_stats(&mut self, client_id: u32, saved: Option<&CharacterSave>) {
        let cfg = &self.stats_cfg;
        let Some(p) = self.players.get_mut(&client_id) else { return };
        match saved.and_then(|cs| cs.stats.clone()) {
            Some(stats) => {
                p.stats = stats;
                p.core.max_health = p.max_hp(cfg);
                p.core.health = saved.map_or(p.core.max_health, |cs| cs.health).min(p.core.max_health);
                p.stats.stamina = p.stats.stamina.min(p.max_stamina(cfg));
            }
            None => {
                let conditioning = p.skills.value(crate::skills::CONDITIONING);
                p.stats = CharacterStats::new(cfg.legacy(p.profession.as_deref()), cfg, conditioning);
                p.stats.point_buy_pending = true;
                let max = p.max_hp(cfg);
                p.core.health = saved.map_or(max, |cs| rescale(cs.health, cs.max_health, max));
                p.core.max_health = max;
            }
        }
    }

    /// A new character's stats from the creation sheet, at full health.
    pub fn start_stats(&mut self, client_id: u32, bought: &Abilities) {
        let cfg = &self.stats_cfg;
        let Some(p) = self.players.get_mut(&client_id) else { return };
        let abilities = cfg.with_bonus(p.profession.as_deref(), bought);
        p.stats = CharacterStats::new(abilities, cfg, p.skills.value(crate::skills::CONDITIONING));
        p.core.max_health = p.max_hp(cfg);
        p.core.health = p.core.max_health;
    }

    pub fn stats_login_note(&self, client_id: u32) -> &'static str {
        match self.players.get(&client_id) {
            Some(p) if p.stats.point_buy_pending =>
                "{Y}Your character was made before stats existed, so every stat is 10 plus your \
                 profession's bonus. Type 'pointbuy' to choose your own, once.{/}\n\n",
            _ => "",
        }
    }
}

pub(super) fn cmd_score(client_id: u32, state: &GameState) -> String {
    let cfg = &state.stats_cfg;
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let s = &p.stats;
    let profession = p.profession.as_deref()
        .and_then(|id| state.creation.profession(id))
        .map_or("No profession", |pr| pr.name.as_str());
    let mut out = format!("{{W}}{:<30}{{/}}{:>33}\n{}\n", p.core.name, profession, "-".repeat(63));
    for (row, group) in Ability::ALL.chunks(3).enumerate() {
        let cells: Vec<String> = group.iter().map(|&a| {
            let score = s.abilities.get(a);
            format!("{{c}}{}{{/}} {score:>2} ({:+}) {}", a.short(), modifier(score), s.trend(a).symbol())
        }).collect();
        out.push_str(&cells.join("   "));
        if row == 1 {
            out.push_str(&format!("   Stat total {:>3} / {}", s.abilities.total(), cfg.total_max));
        }
        out.push('\n');
    }
    let chip_cr = super::economy::carried_credits(p);
    out.push_str(&format!(
        "\n{{c}}Hit points{{/}}  {:>3} / {:<3}        {{c}}Stamina{{/}}    {:>3} / {}\n\
         {{c}}Attunement{{/}}  {:>3}  {}\n\
         {{c}}Exposure{{/}}    {:>3}              {{c}}Composure{{/}}  {:>3} / 100\n\
         {{c}}Friction{{/}}    {:>3}              {{c}}Insight{{/}}    {:>3} / {}\n\
         {{c}}Credits{{/}}     {{Y}}{chip_cr} cr{{/}} (chip)   {{c}}Bank{{/}}       {{Y}}{} cr{{/}}\n",
        p.core.health, p.core.max_health, s.stamina, p.max_stamina(cfg),
        s.attunement.round(), cfg.stage(s.attunement),
        s.exposure.round(), s.composure.round(), s.friction.round(),
        p.study.insight, state.skills_cfg.training.study.insight_cap,
        p.bank_balance));
    out.push_str("\n▲ may rise  ▼ gives way to others  ● stays: stat <name> raise|lower|lock\n");
    if s.point_buy_pending {
        out.push_str("{Y}These stats are provisional. Type 'pointbuy' to choose your own, once.{/}\n");
    }
    out
}

pub(super) fn cmd_stat(ability: Ability, trend: Trend, client_id: u32, state: &mut GameState) -> String {
    let Some(p) = state.players.get_mut(&client_id) else { return String::new() };
    p.stats.set_trend(ability, trend);
    let what = match trend {
        Trend::Raise => "may now rise",
        Trend::Lower => "will now give up points to raising stats once your total is at the cap",
        Trend::Lock  => "will now stay as it is",
    };
    format!("{} {what}.\n", ability.name())
}

const POINTBUY_PROMPT: &str =
    "Type {G}pointbuy <stat> <score>{/} (pointbuy str 14), {G}pointbuy suggested{/}, \
     {G}pointbuy reset{/},\n{G}pointbuy done{/}, or {G}pointbuy back{/} to decide later.\n";

pub(super) fn cmd_pointbuy(args: &str, client_id: u32, state: &mut GameState) -> String {
    let cfg = &state.stats_cfg;
    let Some(p) = state.players.get_mut(&client_id) else { return String::new() };
    if !p.stats.point_buy_pending {
        return "Your stats are already chosen. Point-buy is only for characters made before stats existed.\n"
            .to_string();
    }
    let profession = p.profession.clone();
    let sheet = p.point_buy.get_or_insert_with(|| PointBuy::new(cfg));
    let note = if args.trim().is_empty() {
        String::new()
    } else {
        match sheet.input(args, cfg, profession.as_deref()) {
            SheetResult::Continue(note) => note,
            SheetResult::Back => {
                p.point_buy = None;
                return "Point-buy put aside; your stats stay provisional. Type 'pointbuy' to start again.\n"
                    .to_string();
            }
            SheetResult::Done => {
                let abilities = cfg.with_bonus(profession.as_deref(), &sheet.bought);
                let (old_hp, old_sp) = (p.core.max_health, p.max_stamina(cfg));
                p.stats.abilities = abilities;
                p.stats.point_buy_pending = false;
                p.point_buy = None;
                p.core.max_health = p.max_hp(cfg);
                p.core.health = rescale(p.core.health, old_hp, p.core.max_health);
                p.stats.stamina = rescale(p.stats.stamina, old_sp, p.max_stamina(cfg));
                return format!("{{G}}Your stats are set.{{/}}\n\n{}", cmd_score(client_id, state));
            }
        }
    };
    format!("{note}{}{POINTBUY_PROMPT}", sheet.screen(cfg, profession.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;
    use crate::stats::test_support::config;

    fn state() -> GameState {
        let mut s = make_state();
        s.stats_cfg = config();
        s.players.get_mut(&CLIENT).unwrap().profession = Some("military".into());
        s
    }

    fn run(state: &mut GameState, input: &str) -> String {
        let cmd = crate::commands::parse(input).unwrap();
        crate::color::colorize(&execute(cmd, CLIENT, state).0, false)
    }

    fn old_save(health: u32, max_health: u32) -> CharacterSave {
        let mut cs = make_state().snapshot_character(CLIENT).unwrap();
        (cs.health, cs.max_health, cs.stats) = (health, max_health, None);
        cs
    }

    #[test]
    fn a_save_from_before_stats_gets_legacy_stats_and_scaled_health() {
        let mut s = state();
        s.restore_stats(CLIENT, Some(&old_save(100, 100)));
        let p = &s.players[&CLIENT];
        assert_eq!((p.stats.abilities.con, p.stats.abilities.str), (12, 11));
        assert_eq!((p.core.health, p.core.max_health), (68, 68), "full health stays full, never above the maximum");
        assert!(p.stats.point_buy_pending);
        assert!(s.stats_login_note(CLIENT).contains("pointbuy"));

        let mut s = state();
        s.restore_stats(CLIENT, Some(&old_save(50, 100)));
        assert_eq!(s.players[&CLIENT].core.health, 34, "half health stays half");
    }

    #[test]
    fn a_save_with_stats_keeps_them_and_clamps_health() {
        let mut s = state();
        s.start_stats(CLIENT, &config().professions["military"].suggested);
        let mut cs = s.snapshot_character(CLIENT).unwrap();
        cs.health = 500;
        let mut fresh = state();
        fresh.restore_stats(CLIENT, Some(&cs));
        let p = &fresh.players[&CLIENT];
        assert_eq!(p.stats.abilities.con, 17);
        assert_eq!((p.core.health, p.core.max_health), (88, 88));
        assert!(!p.stats.point_buy_pending);
        assert_eq!(fresh.stats_login_note(CLIENT), "");
    }

    #[test]
    fn a_new_character_gets_the_bought_stats_plus_the_bonus_at_full_health() {
        let mut s = state();
        s.start_stats(CLIENT, &config().professions["military"].suggested);
        let p = &s.players[&CLIENT];
        assert_eq!((p.stats.abilities.con, p.stats.abilities.str, p.stats.abilities.cha), (17, 15, 8));
        assert_eq!((p.core.health, p.core.max_health, p.stats.stamina), (88, 88, 101));
    }

    #[test]
    fn score_shows_stats_vitals_and_the_eye_stats() {
        let mut s = state();
        s.start_stats(CLIENT, &config().professions["military"].suggested);
        let out = run(&mut s, "score");
        for want in ["Tester", "STR 15 (+2) ▲", "CHA  8 (-1) ▲", "Stat total  75 / 90",
                     "Hit points   88 / 88", "Stamina    101 / 101", "Attunement    0  unattuned",
                     "Composure   80 / 100", "Friction     80"] {
            assert!(out.contains(want), "{want}:\n{out}");
        }
        assert!(!out.contains("provisional"));
        assert!(out.lines().all(|l| l.chars().count() <= 80), "{out}");
    }

    #[test]
    fn score_flags_provisional_stats() {
        let mut s = state();
        s.restore_stats(CLIENT, Some(&old_save(100, 100)));
        assert!(run(&mut s, "score").contains("provisional"));
    }

    #[test]
    fn stat_sets_a_direction_that_score_shows_and_saving_keeps() {
        let mut s = state();
        assert!(run(&mut s, "stat str lock").contains("Strength will now stay"));
        assert!(run(&mut s, "score").contains("STR 10 (+0) ●"));
        let cs = s.snapshot_character(CLIENT).unwrap();
        assert_eq!(cs.stats.unwrap().trend(Ability::Str), Trend::Lock);
    }

    #[test]
    fn pointbuy_lets_an_old_character_choose_once() {
        let mut s = state();
        s.restore_stats(CLIENT, Some(&old_save(100, 100)));
        let out = run(&mut s, "pointbuy");
        assert!(out.contains("Points left: 27") && out.contains("pointbuy done"), "{out}");
        assert!(run(&mut s, "pointbuy str 15").contains("Points left: 18"));
        assert!(run(&mut s, "pointbuy done").contains("18 point(s) to spend"));
        let out = run(&mut s, "pointbuy suggested");
        assert!(out.contains("Points left: 0"), "{out}");
        let out = run(&mut s, "pointbuy done");
        assert!(out.contains("Your stats are set") && out.contains("CON 17"), "{out}");
        let p = &s.players[&CLIENT];
        assert!(!p.stats.point_buy_pending && p.point_buy.is_none());
        assert_eq!((p.core.health, p.core.max_health), (88, 88), "full health stays full");
        assert!(run(&mut s, "pointbuy").contains("already chosen"));
    }

    #[test]
    fn pointbuy_back_puts_the_sheet_aside() {
        let mut s = state();
        s.restore_stats(CLIENT, Some(&old_save(100, 100)));
        run(&mut s, "pointbuy str 15");
        assert!(run(&mut s, "pointbuy back").contains("put aside"));
        assert!(run(&mut s, "pointbuy").contains("Points left: 27"), "the sheet starts over");
        assert!(s.players[&CLIENT].stats.point_buy_pending);
    }

    #[test]
    fn rescale_keeps_the_share_and_never_kills() {
        assert_eq!(rescale(100, 100, 60), 60);
        assert_eq!(rescale(1, 100, 60), 1);
        assert_eq!(rescale(0, 100, 60), 0);
        assert_eq!(rescale(30, 0, 60), 60);
        assert_eq!(rescale(30, 100, 0), 0, "a zero maximum does not panic");
    }
}
