//! Core NPCs: the people of the colony, placed from `data/npcs/`, who can be
//! looked at and talked to. They answer through the event system: `talk`
//! raises a `Talk` event, and each NPC's listener produces the reply. See
//! `design/npcs.md`.

use serde::{Deserialize, Serialize};

use crate::color::escape_player_text;
use crate::events::{self, Actions, Actor, Attach, Event, EventKind, Listener, Target};
use crate::game::GameState;
use crate::world::npc_template::NpcTemplate;
use crate::world::PlayerLocation;

/// NPC speech is green so it stands apart from the player's own yellow lines.
pub const SPEECH: &str = "{g}";

/// A player not seen for this long gets `greeting_long_absence`.
pub fn long_absence() -> u64 {
    crate::clock::game_days(7)
}

/// Where an NPC is. Defined by data and never saved: a restart puts everyone
/// back in their home room.
#[derive(Debug, Clone)]
pub struct NpcInstance {
    pub id:        String,
    pub location:  PlayerLocation,
    pub equipment: crate::mob::player::Equipment,
}

/// What an NPC remembers of one player. Only facts the game recorded, so it
/// is always true. Saved with the player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcHistory {
    /// Game time.
    pub first_met:    u64,
    /// Game time.
    pub last_met:     u64,
    pub times_talked: u32,
    /// The first key of each topic asked about, in the order first asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics:       Vec<String>,
}

/// Puts an NPC in its home room and has it answer `talk`.
pub fn place(state: &mut GameState, tmpl: NpcTemplate) {
    let (equipment, _) = crate::mob::player::Equipment::outfit(&tmpl.equipment, &state.world.object_registry);
    state.npcs.push(NpcInstance { id: tmpl.id.clone(), location: PlayerLocation::room(tmpl.home_room), equipment });
    state.npcs.sort_by(|a, b| a.id.cmp(&b.id));
    state.events.register(Box::new(Answers { npc: tmpl.id.clone() }));
    state.world.npc_templates.insert(tmpl.id.clone(), tmpl);
}

/// Places every NPC the world defines.
pub fn place_all(state: &mut GameState) {
    let mut all: Vec<NpcTemplate> = state.world.npc_templates.values().cloned().collect();
    all.sort_by(|a, b| a.id.cmp(&b.id));
    for tmpl in all {
        place(state, tmpl);
    }
}

pub fn here(state: &GameState, loc: PlayerLocation) -> impl Iterator<Item = &NpcTemplate> {
    state.npcs.iter()
        .filter(move |n| n.location == loc)
        .filter_map(|n| state.world.npc_templates.get(&n.id))
}

/// The room lines of the NPCs in a place.
pub fn room_lines(state: &GameState, loc: PlayerLocation) -> Vec<String> {
    here(state, loc).map(|t| t.room_look.clone()).collect()
}

/// The NPC in a place that a player's words name best: a keyword beats a word
/// of a name.
pub fn find_here<'a>(state: &'a GameState, loc: PlayerLocation, input: &str) -> Option<&'a NpcTemplate> {
    here(state, loc)
        .filter_map(|t| t.match_rank(input).map(|r| (r, t)))
        .min_by_key(|(r, t)| (*r, t.id.clone()))
        .map(|(_, t)| t)
}

// --- Dialogue ----------------------------------------------------------------

/// What an NPC heard, with what it knows of the speaker.
pub struct Heard<'a> {
    pub npc:     &'a NpcTemplate,
    pub history: Option<&'a NpcHistory>,
    /// Empty for a greeting.
    pub text:    &'a str,
    pub now:     u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text:  String,
    /// The first key of the topic answered, if one was.
    pub topic: Option<String>,
}

/// Given an NPC, a player and what they said, produce a reply. Written
/// topics now; the AI layer later, with the topics as its fallback.
pub trait Dialogue {
    fn reply(&self, heard: &Heard) -> Reply;
}

pub struct Topics;

impl Dialogue for Topics {
    fn reply(&self, heard: &Heard) -> Reply {
        let npc = heard.npc;
        if heard.text.trim().is_empty() {
            let text = match heard.history {
                None => &npc.greeting,
                Some(h) if heard.now.saturating_sub(h.last_met) >= long_absence() =>
                    npc.greeting_long_absence.as_ref().or(npc.greeting_again.as_ref()).unwrap_or(&npc.greeting),
                Some(_) => npc.greeting_again.as_ref().unwrap_or(&npc.greeting),
            };
            let text = match &npc.hint {
                Some(hint) => format!("{text} {hint}"),
                None       => text.clone(),
            };
            return Reply { text, topic: None };
        }
        let said = spoken_words(heard.text);
        if let Some(story) = npc.story.as_ref().filter(|_| asks_about_self(&said)) {
            return Reply { text: story.clone(), topic: Some(SELF_TOPIC.to_string()) };
        }
        let found = npc.topics.iter()
            .find(|t| t.keys.iter().any(|k| key_heard(k, &said)));
        match found {
            Some(t) => Reply { text: t.reply.clone(), topic: t.keys.first().cloned() },
            None    => Reply { text: npc.fallback.clone(), topic: None },
        }
    }
}

/// What a player said, as lowercase words without punctuation.
fn spoken_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-').to_lowercase())
        .map(|w| w.strip_suffix("'s").map(str::to_string).unwrap_or(w))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The topic id remembered when a player asks an NPC about themselves.
pub const SELF_TOPIC: &str = "self";
/// The topic id remembered when a player asks an NPC what they can teach.
pub const TEACH_TOPIC: &str = "teach";

/// Every NPC answers questions about themselves with their story.
fn asks_about_self(said: &[String]) -> bool {
    const ASKS: [&str; 7] = ["self", "yourself", "you", "your story", "your history", "your past", "who are you"];
    ASKS.contains(&said.join(" ").as_str())
}

/// NPCs with a `teaches` block answer questions about teaching.
fn asks_about_teaching(said: &[String]) -> bool {
    const ASKS: [&str; 9] = [
        "teach", "teaching", "train", "training", "lessons", "learn",
        "teach me", "what can you teach", "what do you teach",
    ];
    ASKS.contains(&said.join(" ").as_str())
}

fn teaching_reply(npc: &NpcTemplate, state: &GameState) -> Option<String> {
    let teaches = npc.teaches.as_ref()?;
    let gap = u32::from(state.skills_cfg.training.teaching.below_teacher);
    let items: Vec<String> = teaches.skills.iter()
        .map(|(id, &val)| {
            let name = state.skills_cfg.skill(id).map_or(id.as_str(), |d| d.name.as_str());
            let cap = val.saturating_sub(gap);
            format!("{name} up to {cap}")
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let list = match items.as_slice() {
        [only] => only.clone(),
        [head @ .., last] => format!("{}, and {last}", head.join(", ")),
        [] => return None,
    };
    let gate = teaches.needs.as_ref().and_then(|n| n.attunement.as_deref())
        .map_or(String::new(), |s| format!(" You'll need {s} Attunement first."));
    Some(format!("I can teach you {list}.{gate} Use 'learn <skill> from {}' when you're ready.", npc.id))
}

/// A topic key is heard when its words were said in a row, each whole or as
/// a plural: "gate" answers "the gates?" but "bar" does not answer "barracks".
fn key_heard(key: &str, said: &[String]) -> bool {
    let key = spoken_words(key);
    let same = |w: &str, k: &str| w == k || w.strip_suffix('s').is_some_and(|s| s == k || s.strip_suffix('e') == Some(k));
    !key.is_empty() && said.windows(key.len()).any(|run| run.iter().zip(&key).all(|(w, k)| same(w, k)))
}

/// Each NPC's ear: it hears `Talk` aimed at it and answers through the queue,
/// the same way an AI reply will arrive later.
struct Answers {
    npc: String,
}

impl Listener for Answers {
    fn name(&self) -> &'static str { "npc_answers" }
    fn kinds(&self) -> &'static [EventKind] { &[EventKind::Talk] }
    fn attached(&self) -> Attach { Attach::Target(Target::Npc(self.npc.clone())) }

    fn after(&self, ev: &Event, state: &GameState, act: &mut Actions) {
        let Some(Actor::Player(id)) = ev.actor else { return };
        let Some(npc) = state.world.npc_templates.get(&self.npc) else { return };
        if asks_about_teaching(&spoken_words(&ev.text))
            && let Some(text) = teaching_reply(npc, state)
        {
            act.npc_say(&self.npc, ev.place, text);
            act.remember(id, &self.npc, Some(TEACH_TOPIC.to_string()));
            return;
        }
        let history = state.players.get(&id).and_then(|p| p.npc_history.get(&self.npc));
        let reply = Topics.reply(&Heard { npc, history, text: &ev.text, now: state.clock.now() });
        act.npc_say(&self.npc, ev.place, reply.text);
        act.remember(id, &self.npc, reply.topic);
    }
}

/// An NPC speaks to everyone in a place, on screen and in the chat window.
pub fn say(state: &mut GameState, npc: &str, place: PlayerLocation, text: &str) {
    let Some(name) = state.world.npc_templates.get(npc).map(|t| t.name.clone()) else { return };
    let line = format!("{SPEECH}{name} says, \"{text}\"{{/}}\n");
    // Players who are editing get it held, like the line it answers.
    let mut ids: Vec<u32> = state.players.iter()
        .filter(|(_, p)| p.core.location == place)
        .map(|(id, _)| *id)
        .collect();
    ids.sort_unstable();
    for id in ids {
        state.push_outbox(id, line.clone());
        state.chat_gmcp(id, "say", &name, &line);
    }
}

pub fn remember(state: &mut GameState, player: u32, npc: &str, topic: Option<String>, now: u64) {
    let Some(p) = state.players.get_mut(&player) else { return };
    let h = p.npc_history.entry(npc.to_string())
        .or_insert_with(|| NpcHistory { first_met: now, ..NpcHistory::default() });
    h.last_met = now;
    h.times_talked = h.times_talked.saturating_add(1);
    if let Some(t) = topic.filter(|t| !h.topics.contains(t)) {
        h.topics.push(t);
    }
}

// --- Commands ----------------------------------------------------------------

/// Splits "<npc> <words>": an NPC's name can be several words, so the longest
/// opening run of words that names someone here is the NPC, and the rest is
/// what is said. Err holds the reply when no one here is named.
fn addressed(input: &str, client_id: u32, state: &GameState) -> Result<(String, String), String> {
    let Some(loc) = state.players.get(&client_id).map(|p| p.core.location) else { return Err(String::new()) };
    let words: Vec<&str> = input.split_whitespace().collect();
    let named: Vec<(&NpcTemplate, usize)> = (1..=words.len()).rev()
        .filter_map(|k| find_here(state, loc, &words[..k].join(" ")).map(|t| (t, k)))
        .collect();
    // The longest run wins, so "gate gua work" is still Priya. But when that
    // run takes every word without naming anyone in full, a whole name with
    // words left over is meant: in "corporal west", "west" is the topic.
    let takes_all_in_part = named.first().is_some_and(|(t, k)| *k == words.len() && !names_whole(t, &words[..*k]));
    let best = named.iter()
        .find(|(t, k)| takes_all_in_part && *k < words.len() && names_whole(t, &words[..*k]))
        .or(named.first());
    match best {
        Some((t, k)) => Ok((t.id.clone(), words[*k..].join(" "))),
        None => {
            let first = words.first().copied().unwrap_or("");
            let player = state.players.iter()
                .filter(|(id, p)| **id != client_id && p.core.location == loc)
                .find(|(_, p)| !first.is_empty() && p.core.name.to_lowercase().starts_with(&first.to_lowercase()));
            Err(match player {
                Some((_, p)) => format!("{} is a player. Use say or whisper to talk to them.\n", p.core.name),
                None         => no_one(first),
            })
        }
    }
}

/// True when every word typed is a whole word of the NPC's names.
fn names_whole(npc: &NpcTemplate, typed: &[&str]) -> bool {
    let known: Vec<String> = npc.names.iter().chain(std::iter::once(&npc.short))
        .flat_map(|n| spoken_words(n))
        .collect();
    typed.iter().all(|w| known.contains(&w.to_lowercase()))
}

/// `talk <npc> [text]`.
pub fn cmd_talk(input: &str, client_id: u32, state: &mut GameState) -> String {
    match addressed(input, client_id, state) {
        Ok((npc, text)) => talk_to(&npc, &text, Said::Talk, client_id, state),
        Err(reply)      => reply,
    }
}

/// `ask <npc> [about] <topic>`: `talk` with the topic as the words.
pub fn cmd_ask(input: &str, client_id: u32, state: &mut GameState) -> String {
    let (npc, rest) = match addressed(input, client_id, state) {
        Ok(found)  => found,
        Err(reply) => return reply,
    };
    let topic = match rest.split_once(char::is_whitespace) {
        Some((first, more)) if first.eq_ignore_ascii_case("about") => more.trim().to_string(),
        _ if rest.eq_ignore_ascii_case("about")                   => String::new(),
        _                                                         => rest,
    };
    if topic.is_empty() {
        let name = state.world.npc_templates.get(&npc).map_or(String::new(), |t| t.name.clone());
        return format!("Ask {name} about what?\n");
    }
    talk_to(&npc, &topic, Said::Ask, client_id, state)
}

fn no_one(name: &str) -> String {
    format!("There's no one here called '{}'.\n", escape_player_text(name))
}

#[derive(Clone, Copy)]
enum Said { Talk, Ask }

fn talk_to(npc: &str, text: &str, said: Said, client_id: u32, state: &mut GameState) -> String {
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let (me, loc) = (p.core.name.clone(), p.core.location);
    let Some(npc_name) = state.world.npc_templates.get(npc).map(|t| t.name.clone()) else { return String::new() };
    let text = text.trim();

    let ev = Event::player(EventKind::Talk, client_id, loc).on(Target::Npc(npc.to_string())).saying(text);
    if let Err(refused) = events::allow(state, &ev) {
        return refused;
    }

    let shown = escape_player_text(text);
    let (mine, theirs) = match (said, text.is_empty()) {
        (_, true)       => (format!("You greet {npc_name}.\n"), format!("{me} greets {npc_name}.\n")),
        (Said::Talk, _) => (format!("{{y}}You say to {npc_name}, \"{shown}\"{{/}}\n"),
                            format!("{{y}}{me} says to {npc_name}, \"{shown}\"{{/}}\n")),
        (Said::Ask, _)  => (format!("{{y}}You ask {npc_name} about {shown}.{{/}}\n"),
                            format!("{{y}}{me} asks {npc_name} about {shown}.{{/}}\n")),
    };
    let mut others: Vec<u32> = state.players.iter()
        .filter(|(id, p)| **id != client_id && p.core.location == loc)
        .map(|(id, _)| *id)
        .collect();
    others.sort_unstable();
    for id in others {
        state.push_outbox(id, theirs.clone());
        state.chat_gmcp(id, "say", &me, &theirs);
    }
    state.chat_gmcp(client_id, "say", &me, &mine);

    events::happened(state, [ev]);

    // The reply is queued like everyone else's copy; the speaker gets theirs
    // right after their own line rather than after the prompt.
    let mut out = mine;
    let queued = std::mem::take(&mut state.outbox);
    for (id, text) in queued {
        if id == client_id {
            out.push_str(&text);
        } else {
            state.outbox.push((id, text));
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commands::Command;
    use crate::game::execute;
    use crate::world::npc_template::Topic;
    use crate::world::{Room, World};

    pub(crate) const ROOM: u32 = 10;

    pub(crate) fn priya() -> NpcTemplate {
        NpcTemplate {
            id: "priya".into(), name: "Priya".into(), names: vec!["priya".into(), "guard".into()],
            short: "Gate Guard Priya".into(),
            room_look: "Gate Guard Priya leans against the gatehouse wall.".into(),
            description: "A tired woman in a patched security jacket.".into(),
            home_room: ROOM, profession: None, faction: None,
            greeting: "First day? Keep to the marked paths.".into(),
            greeting_again: Some("Back again.".into()),
            greeting_long_absence: Some("Haven't seen you in a while.".into()),
            hint: None,
            story: Some("Eight months on this gate.".into()),
            topics: vec![
                Topic { keys: vec!["gate".into(), "south gate".into()], reply: "This gate stays open after dark.".into() },
                Topic { keys: vec!["work".into(), "job".into()], reply: "Runner Kade hires people.".into() },
            ],
            fallback: "Can't help you with that.".into(),
            equipment: vec![],
            teaches: None,
            shop: None,
            persona: None,
        }
    }

    pub(crate) fn state() -> GameState {
        let mut world = World::new();
        world.add_room(Room {
            id: ROOM, name: "South Gate".into(), description: "A gate.".into(),
            breadcrumb_zone: String::new(), breadcrumb_building: String::new(),
            exits: Default::default(), objects: vec![], mob_spawns: vec![],
            shop: None, bank: false,
        });
        let mut s = GameState::new(world);
        place(&mut s, priya());
        s.add_player(1, "c-ash", "Ash", PlayerLocation::room(ROOM));
        s.add_player(2, "c-brin", "Brin", PlayerLocation::room(ROOM));
        s.add_player(3, "c-cato", "Cato", PlayerLocation::room(99));
        s
    }

    fn talk(s: &mut GameState, text: &str) -> String {
        execute(Command::Talk(text.into()), 1, s).0
    }

    #[test]
    fn a_greeting_then_a_different_one_next_time() {
        let mut s = state();
        let out = talk(&mut s, "priya");
        assert_eq!(out, "You greet Priya.\n{g}Priya says, \"First day? Keep to the marked paths.\"{/}\n");
        assert_eq!(s.take_outbox(), vec![
            (2, "Ash greets Priya.\n".to_string()),
            (2, "{g}Priya says, \"First day? Keep to the marked paths.\"{/}\n".to_string()),
        ], "the room sees both; Cato elsewhere sees nothing");
        assert!(talk(&mut s, "priya").ends_with("\"Back again.\"{/}\n"));
    }

    #[test]
    fn every_greeting_ends_with_the_hint() {
        let mut npc = priya();
        npc.hint = Some("Ask me about the gate.".into());
        let met = NpcHistory { first_met: 0, last_met: 0, times_talked: 1, topics: vec![] };
        let greet = |history: Option<&NpcHistory>, now: u64| Topics.reply(&Heard { npc: &npc, history, text: "", now }).text;
        assert_eq!(greet(None, 0), "First day? Keep to the marked paths. Ask me about the gate.");
        assert_eq!(greet(Some(&met), 1), "Back again. Ask me about the gate.");
        assert_eq!(greet(Some(&met), long_absence()), "Haven't seen you in a while. Ask me about the gate.");
        let topic = Topics.reply(&Heard { npc: &npc, history: Some(&met), text: "the gate", now: 1 }).text;
        assert!(!topic.contains("Ask me"), "only greetings carry it");
    }

    #[test]
    fn a_long_absence_has_its_own_greeting() {
        let npc = priya();
        let met = NpcHistory { first_met: 0, last_met: 1_000, times_talked: 1, topics: vec![] };
        let greet = |now: u64, npc: &NpcTemplate| Topics.reply(&Heard { npc, history: Some(&met), text: "", now }).text;
        assert_eq!(greet(1_000 + long_absence() - 1, &npc), "Back again.");
        assert_eq!(greet(1_000 + long_absence(), &npc), "Haven't seen you in a while.");
        let mut plain = priya();
        plain.greeting_long_absence = None;
        assert_eq!(greet(1_000 + long_absence(), &plain), "Back again.", "falls back to the next greeting");
        plain.greeting_again = None;
        assert_eq!(greet(1_000 + long_absence(), &plain), "First day? Keep to the marked paths.");
    }

    #[test]
    fn topics_answer_and_are_remembered() {
        let mut s = state();
        let out = talk(&mut s, "gate guard priya what about the gates?");
        assert!(out.starts_with("{y}You say to Priya, \"what about the gates?\"{/}\n"), "{out}");
        assert!(out.ends_with("\"This gate stays open after dark.\"{/}\n"), "{out}");
        talk(&mut s, "priya any jobs going");
        talk(&mut s, "priya the GATE again");
        let h = &s.players[&1].npc_history["priya"];
        assert_eq!(h.times_talked, 3);
        assert_eq!(h.topics, vec!["gate".to_string(), "work".to_string()], "each topic once, in order");
    }

    #[test]
    fn a_player_who_is_editing_gets_both_sides_held() {
        let mut s = state();
        s.editing.insert(2, Vec::new());
        talk(&mut s, "priya the gate");
        assert!(s.take_outbox().iter().all(|(id, _)| *id != 2), "nothing interrupts the editor");
        let held = &s.held[&2];
        assert_eq!(held.len(), 2, "{held:?}");
        assert!(held[0].contains("Ash says to Priya") && held[1].contains("Priya says,"), "{held:?}");
    }

    #[test]
    fn every_npc_tells_their_story_when_asked_about_themselves() {
        let mut s = state();
        for asked in ["priya self", "priya about yourself", "priya who are you?", "priya your story"] {
            assert!(ask(&mut s, asked).ends_with("{g}Priya says, \"Eight months on this gate.\"{/}\n"), "{asked}");
        }
        assert_eq!(s.players[&1].npc_history["priya"].topics, vec![SELF_TOPIC.to_string()]);
        assert!(!talk(&mut s, "priya do you like the gate").contains("Eight months"), "\"you\" in a longer question is not about her");
        s.world.npc_templates.get_mut("priya").unwrap().story = None;
        assert!(ask(&mut s, "priya self").contains("Can't help you with that."), "no story: the fallback");
    }

    #[test]
    fn a_name_typed_in_full_beats_a_longer_run_that_only_starts_one() {
        let mut s = state();
        s.world.npc_templates.get_mut("priya").unwrap().names.push("sergeant workman".into());
        let out = ask(&mut s, "sergeant work");
        assert!(out.starts_with("{y}You ask Priya about work.{/}"), "\"work\" only starts \"workman\": {out}");
        assert!(talk(&mut s, "sergeant workman").contains("You greet Priya."), "a whole name still greets");
        assert!(ask(&mut s, "sergeant workm work").contains("Runner Kade"), "a shortened name with a topic after it");
        assert!(ask(&mut s, "pri work").contains("Runner Kade"), "a short start of a name still works");
    }

    #[test]
    fn corporal_west_asks_westing_about_the_west() {
        let world = crate::world::loader::load_world(std::path::Path::new("data")).expect("shipped world loads");
        let home = world.npc_templates["westing"].home_room;
        let mut s = GameState::new(world);
        s.add_player(1, "c-ash", "Ash", PlayerLocation::room(home));
        let out = ask(&mut s, "corporal west");
        assert!(out.starts_with("{y}You ask Westing about west.{/}") && out.contains("Rising ground"), "{out}");
        assert!(crate::events::log_report(&s, 1).contains("Talk to westing"), "the log names who was spoken to");
    }

    #[test]
    fn talking_to_a_player_points_to_say() {
        let mut s = state();
        assert_eq!(talk(&mut s, "brin hello"), "Brin is a player. Use say or whisper to talk to them.\n");
    }

    #[test]
    fn a_topic_key_must_be_said_whole() {
        let said = |t: &str| spoken_words(t);
        assert!(key_heard("gate", &said("What about the GATES?")));
        assert!(key_heard("south gate", &said("the south gate's hours")));
        assert!(key_heard("box", &said("those boxes")));
        assert!(!key_heard("bar", &said("the barracks")), "a key is not a prefix");
        assert!(!key_heard("name", &said("I was named Ash")));
        assert!(!key_heard("south gate", &said("the gate south")), "words in order");
    }

    #[test]
    fn anything_else_gets_the_fallback() {
        let mut s = state();
        assert!(talk(&mut s, "priya tell me about the weather").ends_with("\"Can't help you with that.\"{/}\n"));
        assert!(s.players[&1].npc_history["priya"].topics.is_empty());
    }

    fn ask(s: &mut GameState, text: &str) -> String {
        execute(Command::Ask(text.into()), 1, s).0
    }

    #[test]
    fn ask_is_talk_about_a_topic() {
        let mut s = state();
        let out = ask(&mut s, "pri about work");
        assert_eq!(out, "{y}You ask Priya about work.{/}\n{g}Priya says, \"Runner Kade hires people.\"{/}\n");
        assert_eq!(s.take_outbox()[0], (2, "{y}Ash asks Priya about work.{/}\n".to_string()));
    }

    #[test]
    fn about_is_optional_and_names_can_be_several_words() {
        let mut s = state();
        assert!(ask(&mut s, "priya work").starts_with("{y}You ask Priya about work.{/}\n"));
        assert!(ask(&mut s, "gate guard priya the gate").starts_with("{y}You ask Priya about the gate.{/}\n"));
        assert!(ask(&mut s, "priya ABOUT the gate").starts_with("{y}You ask Priya about the gate.{/}\n"));
        assert_eq!(ask(&mut s, "priya about"), "Ask Priya about what?\n");
        assert!(s.players[&1].npc_history["priya"].topics.len() == 2);
    }

    #[test]
    fn nobody_by_that_name() {
        let mut s = state();
        assert_eq!(talk(&mut s, "kade hello"), "There's no one here called 'kade'.\n");
        assert_eq!(ask(&mut s, "kade work"), "There's no one here called 'kade'.\n");
        s.players.get_mut(&1).unwrap().core.location = PlayerLocation::room(99);
        assert!(talk(&mut s, "priya").contains("no one here"), "only NPCs in the same place");
    }

    #[test]
    fn what_a_player_says_cannot_colour_the_room() {
        let mut s = state();
        let out = talk(&mut s, "priya {R}hi");
        assert!(out.starts_with("{y}You say to Priya, \"{{R}hi\"{/}"), "{out}");
    }

    #[test]
    fn an_npc_who_will_not_speak_refuses_before_anything_is_said() {
        use crate::events::Verdict;
        struct Silent;
        impl Listener for Silent {
            fn name(&self) -> &'static str { "silent" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Talk] }
            fn attached(&self) -> Attach { Attach::Target(Target::Npc("priya".into())) }
            fn before(&self, _: &Event, _: &GameState) -> events::Verdict {
                Verdict::Refuse("Priya waves you off.\n".into())
            }
        }
        let mut s = state();
        s.events.register(Box::new(Silent));
        assert_eq!(talk(&mut s, "priya hello"), "Priya waves you off.\n");
        assert!(s.take_outbox().is_empty());
        assert!(s.players[&1].npc_history.is_empty());
    }

    #[test]
    fn listeners_attached_to_an_npc_hear_only_talk_aimed_at_it() {
        use std::cell::Cell;
        use std::rc::Rc;
        struct Counter(Rc<Cell<u32>>);
        impl Listener for Counter {
            fn name(&self) -> &'static str { "counter" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Talk] }
            fn attached(&self) -> Attach { Attach::Target(Target::Npc("maren".into())) }
            fn after(&self, _: &Event, _: &GameState, _: &mut Actions) { self.0.set(self.0.get() + 1); }
        }
        let mut s = state();
        let heard = Rc::new(Cell::new(0));
        s.events.register(Box::new(Counter(heard.clone())));
        talk(&mut s, "priya hello");
        assert_eq!(heard.get(), 0);
    }

    #[test]
    fn npcs_can_be_looked_at_as_people() {
        let mut s = state();
        let out = execute(Command::LookAt("guard".into()), 1, &mut s).0;
        assert_eq!(out, "{M}Gate Guard Priya [person]{/}\nA tired woman in a patched security jacket.\n");
        let out = execute(Command::Examine("priya".into()), 1, &mut s).0;
        assert!(out.starts_with("{M}Gate Guard Priya [person]{/}\n"), "{out}");
    }

    #[test]
    fn examine_shows_what_an_npc_wears() {
        let mut world = World::new();
        world.add_room(Room {
            id: ROOM, name: "South Gate".into(), description: "A gate.".into(),
            breadcrumb_zone: String::new(), breadcrumb_building: String::new(),
            exits: Default::default(), objects: vec![], mob_spawns: vec![],
            shop: None, bank: false,
        });
        for t in [crate::mob::player::gear_tests::gear("jacket", "torso", false),
                  crate::mob::player::gear_tests::gear("pistol", "weapon", false)] {
            world.object_registry.insert(t.id.clone(), t);
        }
        let mut s = GameState::new(world);
        let mut npc = priya();
        npc.equipment = vec!["jacket".into(), "pistol".into()];
        place(&mut s, npc);
        s.add_player(1, "c-ash", "Ash", PlayerLocation::room(ROOM));
        let out = execute(Command::Examine("priya".into()), 1, &mut s).0;
        assert!(out.ends_with("jacket.\n{c}Wearing:{/}\n  * a jacket\n{c}Holding:{/}\n  * a pistol\n"), "{out}");
        let out = execute(Command::LookAt("priya".into()), 1, &mut s).0;
        assert!(!out.contains("Wearing"), "a glance shows no gear: {out}");
        let out = execute(Command::Examine("priya".into()), 1, &mut state()).0;
        assert!(out.ends_with("{c}Nothing worn or held.{/}\n"), "{out}");
    }

    #[test]
    fn the_room_shows_npcs_and_gmcp_lists_them() {
        let s = state();
        let room = crate::game::describe_location(1, &s);
        assert!(room.contains("Gate Guard Priya leans against the gatehouse wall."), "{room}");
        let items = crate::gmcp::room_items(&s, 1, PlayerLocation::room(ROOM));
        let npc = items.iter().find(|i| i.id == "npc-priya").expect("listed");
        assert_eq!((npc.name.as_str(), npc.attrib.as_str()), ("Gate Guard Priya", "m"));
    }

    #[test]
    fn what_an_npc_remembers_survives_a_save() {
        let mut s = state();
        talk(&mut s, "priya the gate");
        let saved = s.snapshot_character(1).unwrap();
        let json = serde_json::to_string(&saved).unwrap();
        let back: crate::persist::CharacterSave = serde_json::from_str(&json).unwrap();
        s.remove_player(1);
        s.add_player(1, "c-ash", "Ash", PlayerLocation::room(ROOM));
        s.restore_saved(1, &back);
        assert_eq!(s.players[&1].npc_history["priya"].topics, vec!["gate".to_string()]);
        assert!(talk(&mut s, "priya").contains("Back again."));
    }

    #[test]
    fn every_shipped_topic_answers_to_each_of_its_keys() {
        let world = crate::world::loader::load_world(std::path::Path::new("data")).expect("shipped world loads");
        assert!(world.npc_templates.len() >= 4, "the first cast is shipped");
        for npc in world.npc_templates.values() {
            for (i, topic) in npc.topics.iter().enumerate() {
                for key in &topic.keys {
                    let got = Topics.reply(&Heard { npc, history: None, text: key, now: 0 });
                    assert_eq!(got.text, topic.reply, "{}: key '{key}' of topic {} is taken by an earlier topic", npc.id, i + 1);
                }
            }
            assert!(npc.hint.is_some(), "{}: the first cast reminds players what to ask", npc.id);
            assert!(npc.story.is_some(), "{}: the first cast can tell their story", npc.id);
            for text in [&npc.greeting, &npc.fallback].into_iter().chain(npc.story.as_ref()) {
                assert!(!text.contains('"'), "{}: replies are speech, so no quotes inside: {text}", npc.id);
            }
        }
    }

    #[test]
    fn the_shipped_gear_fills_every_slot_and_dresses_the_cast() {
        use crate::world::object::{EquipSlot, ObjectCategory};
        let world = crate::world::loader::load_world(std::path::Path::new("data")).expect("shipped world loads");
        for slot in EquipSlot::all() {
            let fits = |t: &&crate::world::ObjectTemplate| match slot {
                EquipSlot::MainHand => matches!(t.category, ObjectCategory::Weapon),
                _ => t.equip_slot.is_some_and(|s| s.positions().contains(&slot)),
            };
            assert!(world.object_registry.values().any(|t| fits(&t)), "nothing to wear on the {}", slot.label());
        }
        let s = GameState::new(world);
        let priya = s.npcs.iter().find(|n| n.id == "priya").expect("placed");
        let holster = priya.equipment.waist.as_ref().expect("a holster");
        assert_eq!(holster.contents[0].template_id, "service_pistol");
        assert!(s.npcs.iter().all(|n| n.equipment.torso.is_some()), "everyone is dressed");
    }

    #[test]
    fn npcs_stand_in_their_home_room() {
        let s = state();
        assert_eq!(room_lines(&s, PlayerLocation::room(ROOM)), vec!["Gate Guard Priya leans against the gatehouse wall."]);
        assert!(room_lines(&s, PlayerLocation::room(99)).is_empty());
    }

    #[test]
    fn a_keyword_beats_a_word_of_another_name() {
        let mut s = state();
        let mut kade = priya();
        kade.id = "kade".into();
        kade.name = "Kade".into();
        kade.names = vec!["kade".into(), "runner".into()];
        kade.short = "Kade, who guards nothing".into();
        place(&mut s, kade);
        assert_eq!(find_here(&s, PlayerLocation::room(ROOM), "guard").unwrap().id, "priya");
    }

    #[test]
    fn asking_a_teaching_npc_about_teach_lists_skills_and_ceilings() {
        let mut s = state();
        s.skills_cfg = crate::skills::SkillsConfig::load(std::path::Path::new("data/world/skills.json")).unwrap();
        let mut t = priya();
        t.teaches = Some(crate::skills::Teaches {
            skills: [("navigation".to_string(), 55), ("perception".to_string(), 65)].into_iter().collect(),
            needs: Some(crate::skills::TeacherNeeds { attunement: Some("early".to_string()) }),
        });
        place(&mut s, t);
        let reply = teaching_reply(s.world.npc_templates.get("priya").unwrap(), &s).unwrap();
        assert!(reply.contains("Navigation up to 25") && reply.contains("Perception up to 35"), "{reply}");
        assert!(reply.contains("early Attunement"), "{reply}");
        assert!(asks_about_teaching(&spoken_words("teach")));
        assert!(asks_about_teaching(&spoken_words("what can you teach?")));
        assert!(!asks_about_teaching(&spoken_words("the gate")));
    }
}
