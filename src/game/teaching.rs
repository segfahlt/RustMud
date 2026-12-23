//! Teaching: a teacher in the same group and place as a student multiplies
//! the student's chance to improve through use. The design is "Teaching" in
//! `design/skills.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::*;
use crate::skills::{Found, Tenths};

/// A teacher helping a student with one skill.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub teacher: u32,
    pub student: u32,
    pub skill:   String,
}

/// Lessons under way, and offers waiting for the student (by student).
/// Not saved: they need the group, which lasts only while connected.
#[derive(Debug, Default)]
pub struct Lessons {
    sessions: Vec<Session>,
    offers:   HashMap<u32, Session>,
}

impl Lessons {
    fn find(&self, student: u32, skill: &str) -> Option<&Session> {
        self.sessions.iter().find(|x| x.student == student && x.skill == skill)
    }

    fn involving(&self, client_id: u32) -> impl Iterator<Item = &Session> {
        self.sessions.iter().filter(move |x| x.teacher == client_id || x.student == client_id)
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty() && self.offers.is_empty()
    }

    /// Records an offer; returns the one it replaces.
    fn offer(&mut self, session: Session) -> Option<Session> {
        self.offers.insert(session.student, session)
    }

    fn has_offer_involving(&self, client_id: u32) -> bool {
        self.offers.iter().any(|(to, x)| *to == client_id || x.teacher == client_id)
    }

    fn take_offer(&mut self, student: u32) -> Option<Session> {
        self.offers.remove(&student)
    }

    /// Starts a lesson; returns the lesson in the same skill it replaces.
    fn start(&mut self, session: Session) -> Option<Session> {
        let old = self.find(session.student, &session.skill).cloned();
        self.end(session.student, &session.skill);
        self.sessions.push(session);
        old
    }

    fn end(&mut self, student: u32, skill: &str) {
        self.sessions.retain(|x| !(x.student == student && x.skill == skill));
    }

    /// Ends every lesson and offer that needs this player; returns the
    /// lessons and the offers.
    fn end_all(&mut self, client_id: u32) -> (Vec<Session>, Vec<Session>) {
        let (offers, kept): (HashMap<u32, Session>, HashMap<u32, Session>) = std::mem::take(&mut self.offers)
            .into_iter()
            .partition(|(to, x)| *to == client_id || x.teacher == client_id);
        self.offers = kept;
        let (ended, kept) = std::mem::take(&mut self.sessions).into_iter()
            .partition(|x| x.teacher == client_id || x.student == client_id);
        self.sessions = kept;
        (ended, offers.into_values().collect())
    }

    /// Moves a player's lessons and offers to a new connection.
    pub fn rekey(&mut self, from: u32, to: u32) {
        let swap = |id: &mut u32| if *id == from { *id = to };
        for x in self.sessions.iter_mut().chain(self.offers.values_mut()) {
            swap(&mut x.teacher);
            swap(&mut x.student);
        }
        if let Some(x) = self.offers.remove(&from) {
            self.offers.insert(to, x);
        }
    }
}

/// How much faster teaching has raised each skill today, by skill id: the
/// real day (days since the epoch) and the tenths gained that day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Taught(BTreeMap<String, (u64, u16)>);

impl Taught {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn today(&self, skill: &str, day: u64) -> u16 {
        self.0.get(skill).filter(|(d, _)| *d == day).map_or(0, |(_, t)| *t)
    }

    pub(super) fn add(&mut self, skill: &str, day: u64) -> u16 {
        self.add_tenths(skill, day, 1)
    }

    pub(super) fn add_tenths(&mut self, skill: &str, day: u64, amount: u16) -> u16 {
        let now = self.today(skill, day).saturating_add(amount);
        self.0.insert(skill.to_string(), (day, now));
        now
    }
}

pub(super) fn today() -> u64 {
    unix_ms_now() / 86_400_000
}

fn name(state: &GameState, id: u32) -> String {
    state.players.get(&id).map_or_else(String::new, |p| p.core.name.clone())
}

impl GameState {
    /// The teacher helping with `skill` right now: in the student's group and
    /// place, still far enough ahead, and with today's allowance not used up.
    pub fn teacher_for(&self, student: u32, skill: &str) -> Option<u32> {
        let rules = &self.skills_cfg.training.teaching;
        let s = self.players.get(&student)?;
        let session = self.lessons.find(student, skill)?;
        let t = self.players.get(&session.teacher)?;
        let ceiling = t.skills.value(skill).0.saturating_sub(rules.below_teacher * 10);
        let fresh = s.taught.today(skill, today()) < rules.daily_tenths();
        (self.groups.together(student, session.teacher) && t.core.location == s.core.location
            && s.skills.value(skill).0 < ceiling && fresh)
            .then_some(session.teacher)
    }

    /// Counts a gain made with a teacher's help, tells the teacher, and ends
    /// the session when today's allowance is used.
    pub(super) fn taught_gain(&mut self, student: u32, teacher: u32, skill: &str, lines: &mut Vec<String>) {
        let limit = self.skills_cfg.training.teaching.daily_tenths();
        let Some(s) = self.players.get_mut(&student) else { return };
        let done = s.taught.add(skill, today()) >= limit;
        let (student_name, value) = (s.core.name.clone(), s.skills.value(skill));
        let skill_name = self.skills_cfg.skill(skill).map_or(skill.to_string(), |d| d.name.clone());
        let teacher_name = name(self, teacher);
        self.push_outbox(teacher, format!("{{c}}With your help, {student_name}'s {skill_name} rises to {value}.{{/}}\n"));
        if done {
            self.lessons.end(student, skill);
            lines.push(format!("{{c}}That is all {teacher_name} can add to your {skill_name} today.{{/}}\n"));
            self.push_outbox(teacher, format!("{{c}}That is all you can add to {student_name}'s {skill_name} today.{{/}}\n"));
        }
    }

    /// Ends every session and offer that needs this player, telling the other side.
    pub(super) fn end_sessions(&mut self, client_id: u32, why: &str) {
        let (ended, offers) = self.lessons.end_all(client_id);
        let who = name(self, client_id);
        for x in ended {
            let other = if x.teacher == client_id { x.student } else { x.teacher };
            let skill = self.skill_name(&x.skill);
            self.push_outbox(other, format!("{{c}}The {skill} lessons with {who} are over: {why}.{{/}}\n"));
        }
        for x in offers {
            let other = if x.teacher == client_id { x.student } else { x.teacher };
            let skill = self.skill_name(&x.skill);
            self.push_outbox(other, format!("{{c}}The offer of {skill} lessons with {who} is off: {why}.{{/}}\n"));
        }
    }

    fn skill_name(&self, id: &str) -> String {
        self.skills_cfg.skill(id).map_or(id.to_string(), |d| d.name.clone())
    }

}

pub(super) fn cmd_teach(args: &str, client_id: u32, state: &mut GameState) -> String {
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.as_slice() {
        [] => teach_list(client_id, state),
        ["accept"] => teach_accept(client_id, state),
        ["stop"] => {
            if state.lessons.involving(client_id).next().is_none() && !state.lessons.has_offer_involving(client_id) {
                return "You are not teaching or being taught.\n".to_string();
            }
            state.end_sessions(client_id, "they stopped");
            "You stop the lessons.\n".to_string()
        }
        [target, skill @ ..] if !skill.is_empty() => teach_offer(target, &skill.join(" "), client_id, state),
        _ => "Usage: teach <player> <skill>, teach accept, teach stop\n".to_string(),
    }
}

fn teach_list(client_id: u32, state: &GameState) -> String {
    let mine: Vec<String> = state.lessons.involving(client_id)
        .map(|x| {
            let skill = state.skills_cfg.skill(&x.skill).map_or(x.skill.as_str(), |d| d.name.as_str());
            format!("{} is teaching {} {skill}.\n", name(state, x.teacher), name(state, x.student))
        })
        .collect();
    if mine.is_empty() {
        return "No lessons under way. A teacher in your group types 'teach <player> <skill>'.\n".to_string();
    }
    mine.concat()
}

fn teach_offer(target: &str, skill: &str, client_id: u32, state: &mut GameState) -> String {
    let rules = &state.skills_cfg.training.teaching;
    let Some(student) = state.find_player_by_name(target) else {
        return format!("'{}' is not online.\n", escape_player_text(target));
    };
    if student == client_id {
        return "Practice is how you teach yourself.\n".to_string();
    }
    if !state.groups.together(client_id, student) {
        return format!("{} must be in your group first ('group invite').\n", name(state, student));
    }
    let def = match state.skills_cfg.find(skill) {
        Found::One(def) => def,
        Found::Several(defs) => {
            let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
            return format!("'{}' could be {}. Type more of the name.\n", escape_player_text(skill), names.join(", "));
        }
        Found::None => return format!("There is no skill called '{}'.\n", escape_player_text(skill)),
    };
    let (mine, theirs) = (state.players[&client_id].skills.value(&def.id), state.players[&student].skills.value(&def.id));
    let gap = Tenths(rules.below_teacher * 10);
    if mine.0 <= theirs.0 + gap.0 {
        return format!("To teach {} you must be more than {} points ahead. You have {mine}; {} has {theirs}.\n",
            def.name, rules.below_teacher, name(state, student));
    }
    let rules_t = crate::game::training::Rules { skills: &state.skills_cfg, stats: &state.stats_cfg };
    if !crate::game::training::can_learn(&state.players[&student], def, &rules_t) {
        return format!("{} cannot learn {} by doing it yet: it needs {}.\n", name(state, student), def.name,
            if def.attunement.is_some() { "Attunement first" } else { "some training first, from study or a teacher in the world" });
    }
    if state.players[&student].taught.today(&def.id, today()) >= rules.daily_tenths() {
        return format!("{} has learned all the {} a teacher can add today.\n", name(state, student), def.name);
    }
    let (skill_id, skill_name) = (def.id.clone(), def.name.clone());
    let session = Session { teacher: client_id, student, skill: skill_id };
    let who = name(state, client_id);
    if let Some(old) = state.lessons.offer(session).filter(|old| old.teacher != client_id) {
        let skill = state.skill_name(&old.skill);
        state.push_outbox(old.teacher, format!(
            "{{c}}Your offer to teach {} {skill} is replaced by {who}'s.{{/}}\n", name(state, student)));
    }
    state.push_outbox(student, format!("{{c}}{who} offers to teach you {skill_name}. Type 'teach accept'.{{/}}\n"));
    format!("You offer to teach {} {skill_name}.\n", name(state, student))
}

fn teach_accept(client_id: u32, state: &mut GameState) -> String {
    let Some(offer) = state.lessons.take_offer(client_id) else {
        return "Nobody has offered to teach you.\n".to_string();
    };
    if !state.groups.together(client_id, offer.teacher) {
        return format!("{} is no longer in your group.\n", name(state, offer.teacher));
    }
    let skill = state.skills_cfg.skill(&offer.skill).map_or(offer.skill.clone(), |d| d.name.clone());
    let who = name(state, client_id);
    state.push_outbox(offer.teacher, format!("{{c}}{who} accepts your teaching in {skill}. Work at it together.{{/}}\n"));
    let teacher = name(state, offer.teacher);
    let new_teacher = offer.teacher;
    if let Some(old) = state.lessons.start(offer).filter(|old| old.teacher != new_teacher) {
        state.push_outbox(old.teacher, format!(
            "{{c}}The {skill} lessons with {who} are over: they are learning from {teacher} now.{{/}}\n"));
    }
    format!("{{c}}{teacher} is teaching you {skill}. While you work at it together, you learn faster.{{/}}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;

    const ASH: u32 = 1;

    /// Tester (Navigation 60) and Ash (0) grouped in the same place; every
    /// gain roll succeeds.
    fn state() -> GameState {
        let mut s = make_state();
        s.skills_cfg = crate::skills::SkillsConfig::load(std::path::Path::new("data/world/skills.json")).unwrap();
        s.skills_cfg.training.gain.chance = 1.0;
        s.skills_cfg.training.gain.scale = 1e9;
        s.skills_cfg.training.gain.cooldown_secs = 0;
        s.stats_cfg.growth.chance = 1e-12;
        s.add_player(ASH, "ash", "Ash", start_loc());
        s.players.get_mut(&CLIENT).unwrap().skills.set_value("navigation", Tenths(600));
        execute(Command::Group("invite ash".into()), CLIENT, &mut s);
        execute(Command::Group("accept".into()), ASH, &mut s);
        s.take_outbox();
        s
    }

    fn teach(s: &mut GameState, who: u32, args: &str) -> String {
        execute(Command::Teach(args.to_string()), who, s).0
    }

    fn told(s: &mut GameState, who: u32) -> String {
        s.take_outbox().into_iter().filter(|(id, _)| *id == who).map(|(_, t)| t).collect()
    }

    #[test]
    fn losing_the_gateway_ends_groups_and_lessons() {
        let mut s = state();
        teach(&mut s, CLIENT, "ash navigation");
        teach(&mut s, ASH, "accept");
        s.drop_all_connections();
        assert!(s.players.is_empty() && s.outbox.is_empty());
        s.add_player(CLIENT, "cy", "Cy", start_loc());
        s.add_player(ASH, "di", "Di", start_loc());
        assert!(!s.groups.together(CLIENT, ASH), "new clients with the old numbers start ungrouped");
        assert!(s.lessons.is_empty() && s.teacher_for(ASH, "navigation").is_none());
    }

    #[test]
    fn offer_accept_and_stop() {
        let mut s = state();
        assert_eq!(teach(&mut s, CLIENT, "ash navigation"), "You offer to teach Ash Navigation.\n");
        assert!(told(&mut s, ASH).contains("Tester offers to teach you Navigation. Type 'teach accept'."));
        assert!(teach(&mut s, ASH, "accept").contains("Tester is teaching you Navigation."));
        assert!(told(&mut s, CLIENT).contains("Ash accepts your teaching in Navigation."));
        assert_eq!(teach(&mut s, ASH, ""), "Tester is teaching Ash Navigation.\n");
        assert_eq!(s.teacher_for(ASH, "navigation"), Some(CLIENT));
        assert_eq!(teach(&mut s, CLIENT, "stop"), "You stop the lessons.\n");
        assert!(told(&mut s, ASH).contains("The Navigation lessons with Tester are over: they stopped."));
        assert_eq!(s.teacher_for(ASH, "navigation"), None);
    }

    #[test]
    fn stop_withdraws_an_offer_not_yet_accepted() {
        let mut s = state();
        teach(&mut s, CLIENT, "ash navigation");
        s.take_outbox();
        assert_eq!(teach(&mut s, CLIENT, "stop"), "You stop the lessons.\n");
        assert!(told(&mut s, ASH).contains("The offer of Navigation lessons with Tester is off: they stopped."));
        assert_eq!(teach(&mut s, ASH, "accept"), "Nobody has offered to teach you.\n");
    }

    #[test]
    fn a_replaced_teacher_is_told() {
        const BO: u32 = 2;
        let mut s = state();
        s.add_player(BO, "bo", "Bo", start_loc());
        s.players.get_mut(&BO).unwrap().skills.set_value("navigation", Tenths(700));
        execute(Command::Group("invite bo".into()), CLIENT, &mut s);
        execute(Command::Group("accept".into()), BO, &mut s);
        teach(&mut s, CLIENT, "ash navigation");
        s.take_outbox();
        teach(&mut s, BO, "ash navigation");
        assert!(told(&mut s, CLIENT).contains("Your offer to teach Ash Navigation is replaced by Bo's."));

        teach(&mut s, CLIENT, "ash navigation");
        teach(&mut s, ASH, "accept");
        teach(&mut s, BO, "ash navigation");
        s.take_outbox();
        teach(&mut s, ASH, "accept");
        assert!(told(&mut s, CLIENT).contains("The Navigation lessons with Ash are over: they are learning from Bo now."));
        assert_eq!(s.teacher_for(ASH, "navigation"), Some(BO));
    }

    #[test]
    fn a_new_connection_keeps_the_lessons() {
        let mut s = state();
        teach(&mut s, CLIENT, "ash navigation");
        teach(&mut s, ASH, "accept");
        assert!(s.transfer_player(ASH, 7));
        s.remove_player(ASH);
        assert_eq!(s.teacher_for(7, "navigation"), Some(CLIENT));
        assert_eq!(teach(&mut s, 7, ""), "Tester is teaching Ash Navigation.\n");
    }

    #[test]
    fn refusals() {
        let mut s = state();
        assert_eq!(teach(&mut s, CLIENT, "tester navigation"), "Practice is how you teach yourself.\n");
        assert_eq!(teach(&mut s, CLIENT, "ash juggling"), "There is no skill called 'juggling'.\n");
        assert_eq!(teach(&mut s, CLIENT, "ash medicine"),
                   "To teach Medicine you must be more than 30 points ahead. You have 0.0; Ash has 0.0.\n");
        assert_eq!(teach(&mut s, ASH, "accept"), "Nobody has offered to teach you.\n");
        s.players.get_mut(&CLIENT).unwrap().skills.set_value("surgery", Tenths(600));
        assert_eq!(teach(&mut s, CLIENT, "ash surgery"),
                   "Ash cannot learn Surgery by doing it yet: it needs some training first, from study or a teacher in the world.\n");
        assert_eq!(teach(&mut s, CLIENT, "ash {r}x"), "There is no skill called '{{r}x'.\n");
        execute(Command::Group("leave".into()), ASH, &mut s);
        assert_eq!(teach(&mut s, CLIENT, "ash navigation"), "Ash must be in your group first ('group invite').\n");
    }

    #[test]
    fn help_needs_the_teacher_here_and_stops_at_the_ceiling() {
        let mut s = state();
        teach(&mut s, CLIENT, "ash navigation");
        teach(&mut s, ASH, "accept");
        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID + 1);
        assert_eq!(s.teacher_for(ASH, "navigation"), None, "the teacher is elsewhere");
        s.players.get_mut(&CLIENT).unwrap().core.location = start_loc();
        s.players.get_mut(&ASH).unwrap().skills.set_value("navigation", Tenths(300));
        assert_eq!(s.teacher_for(ASH, "navigation"), None, "30 below the teacher");
        s.players.get_mut(&ASH).unwrap().skills.set_value("navigation", Tenths(299));
        assert_eq!(s.teacher_for(ASH, "navigation"), Some(CLIENT));
    }

    #[test]
    fn taught_gains_count_toward_a_daily_limit_and_are_saved() {
        let mut s = state();
        teach(&mut s, CLIENT, "ash navigation");
        teach(&mut s, ASH, "accept");
        s.take_outbox();
        for _ in 0..10 {
            s.practise(ASH, "navigation", 0.0);
        }
        assert_eq!(s.players[&ASH].skills.value("navigation"), Tenths(10));
        assert_eq!(s.players[&ASH].taught.today("navigation", today()), 10);
        let teacher = told(&mut s, CLIENT);
        assert!(teacher.contains("With your help, Ash's Navigation rises to 0.1."), "{teacher}");
        assert!(teacher.contains("That is all you can add to Ash's Navigation today."));
        assert!(s.lessons.is_empty(), "the day's allowance ends the lessons");
        assert!(teach(&mut s, CLIENT, "ash navigation").contains("has learned all the Navigation a teacher can add today"));

        let saved = serde_json::to_string(&s.players[&ASH].taught).unwrap();
        let back: Taught = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.today("navigation", today()), 10);
        assert_eq!(back.today("navigation", today() + 1), 0, "a new day starts afresh");
    }

    #[test]
    fn teaching_multiplies_the_gain_chance() {
        use rand::SeedableRng;
        let s = state();
        let rules = crate::game::training::Rules { skills: &s.skills_cfg, stats: &s.stats_cfg };
        let mut skills = s.skills_cfg.clone();
        skills.training.gain.chance = 0.34;
        let rules = crate::game::training::Rules { skills: &skills, ..rules };
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        let gains = |boost: f64, rng: &mut rand::rngs::StdRng| (0..200).filter(|_| {
            let mut p = crate::mob::player::Player::new(MobCore::new(9, "Ash", 60, start_loc()), "ash");
            let mut recent = crate::game::training::Recent::default();
            crate::game::training::practise_with(&mut p, &mut recent, "navigation", 0.0, boost, &rules, rng,
                std::time::Instant::now());
            p.skills.value("navigation") > Tenths(0)
        }).count();
        assert_eq!(gains(3.0, &mut rng), 200, "0.34 x 3 always gains");
        let alone = gains(1.0, &mut rng);
        assert!((40..100).contains(&alone), "about a third alone: {alone}");
    }
}
