//! Action events: the one path by which the world notices what happens in it.
//! A command asks whether an action may happen (`allow`), does it, then
//! reports it (`happened`). Listeners never change the world themselves; they
//! ask for actions, which the dispatcher applies. See `design/events.md`.

use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use crate::game::GameState;
use crate::world::{Direction, PlayerLocation};

/// Most events one chain may cause before it is stopped.
pub const MAX_CHAIN: usize = 64;
pub const LOG_SIZE: usize = 200;
/// A listener slower than this is logged.
const SLOW: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Arrive,
    Leave,
    Login,
    Logout,
    /// A player speaks to an NPC; `text` is empty for a greeting.
    Talk,
}

impl EventKind {
    /// Whether a listener may refuse this kind before it happens.
    pub fn can_refuse(self) -> bool {
        matches!(self, EventKind::Leave | EventKind::Talk)
    }
}

/// The thing an event acts on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// By template id.
    Npc(String),
}

/// What a listener hears: everything of its kinds, or only what happens to
/// one thing or in one place. Attached listeners are offered an event before
/// listeners that hear everything, so the one acted on answers first.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Attach {
    Everywhere,
    Target(Target),
    Place(PlayerLocation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    Player(u32),
}

/// How a move was made, as the people at either end saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// By an exit. On `Leave` the way taken; on `Arrive` the way come from.
    Exit(Direction),
    /// Into a building from the area outside it.
    Inside,
    /// Out of a building into its area.
    Outside,
    /// Not by any way others could follow: teleport, login, logout.
    Unseen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub kind:   EventKind,
    pub actor:  Option<Actor>,
    pub place:  PlayerLocation,
    pub route:  Route,
    pub target: Option<Target>,
    pub text:   String,
}

impl Event {
    pub fn new(kind: EventKind, actor: Option<Actor>, place: PlayerLocation) -> Self {
        Event { kind, actor, place, route: Route::Unseen, target: None, text: String::new() }
    }

    pub fn on(mut self, target: Target) -> Self {
        self.target = Some(target);
        self
    }

    pub fn saying(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub fn player(kind: EventKind, client_id: u32, place: PlayerLocation) -> Self {
        Event::new(kind, Some(Actor::Player(client_id)), place)
    }

    pub fn by(mut self, route: Route) -> Self {
        self.route = route;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Refuse(String),
}

/// Who a message goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    Player(u32),
    /// Every player in the place, except one.
    Place { place: PlayerLocation, except: Option<u32> },
}

/// What a listener asks for. The dispatcher applies them in order once the
/// listener returns.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Message { to: Audience, text: String },
    /// An NPC speaks aloud to everyone in a place.
    NpcSay { npc: String, place: PlayerLocation, text: String },
    /// An NPC remembers talking with a player, and the topic if one matched.
    Remember { player: u32, npc: String, topic: Option<String> },
    /// A player exercises a skill on a task of this many points (`game::training`).
    Practise { player: u32, skill: &'static str, difficulty: f64 },
    Raise(Event),
}

#[derive(Debug, Default)]
pub struct Actions(Vec<Action>);

impl Actions {
    pub fn message(&mut self, to: Audience, text: impl Into<String>) {
        self.0.push(Action::Message { to, text: text.into() });
    }

    pub fn raise(&mut self, ev: Event) {
        self.0.push(Action::Raise(ev));
    }

    pub fn npc_say(&mut self, npc: &str, place: PlayerLocation, text: impl Into<String>) {
        self.0.push(Action::NpcSay { npc: npc.to_string(), place, text: text.into() });
    }

    pub fn practise(&mut self, player: u32, skill: &'static str, difficulty: f64) {
        self.0.push(Action::Practise { player, skill, difficulty });
    }

    pub fn remember(&mut self, player: u32, npc: &str, topic: Option<String>) {
        self.0.push(Action::Remember { player, npc: npc.to_string(), topic });
    }
}

pub trait Listener {
    fn name(&self) -> &'static str;
    /// The kinds this listener hears; it is offered nothing else.
    fn kinds(&self) -> &'static [EventKind];
    fn attached(&self) -> Attach { Attach::Everywhere }
    /// Lower runs first; equal priorities run in the order registered.
    fn priority(&self) -> i32 { 0 }
    fn before(&self, _ev: &Event, _state: &GameState) -> Verdict { Verdict::Allow }
    fn after(&self, _ev: &Event, _state: &GameState, _act: &mut Actions) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Refused { by: &'static str, reason: String },
    /// The chain hit `MAX_CHAIN`; this event and the rest were dropped.
    ChainStopped,
    ListenerFailed(&'static str),
    ListenerSlow { name: &'static str, ms: u128 },
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub game_time: u64,
    pub event:     Event,
    /// Taken when the entry is made: client ids are reused once a player leaves.
    pub actor:     String,
    pub outcome:   Outcome,
}

/// The registered listeners, indexed by kind and by what they are attached
/// to, so an event only visits listeners that could care; and the log.
#[derive(Default)]
pub struct Events {
    listeners: Vec<Box<dyn Listener>>,
    by_kind:   HashMap<(EventKind, Attach), Vec<usize>>,
    pub log:   VecDeque<LogEntry>,
}

impl Events {
    pub fn standard() -> Self {
        let mut events = Events::default();
        events.register(Box::new(Presence));
        events.register(Box::new(crate::game::training::Exercise));
        events
    }

    pub fn register(&mut self, listener: Box<dyn Listener>) {
        let idx = self.listeners.len();
        let attach = listener.attached();
        for &kind in listener.kinds() {
            let list = self.by_kind.entry((kind, attach.clone())).or_default();
            list.push(idx);
            let listeners = &self.listeners;
            let priority = |i: usize| if i == idx { listener.priority() } else { listeners[i].priority() };
            // Stable: equal priorities keep the order they were registered in.
            list.sort_by_key(|&i| priority(i));
        }
        self.listeners.push(listener);
    }

    /// The listeners offered `ev`, in order: those attached to its target,
    /// then to its place, then those that hear everywhere.
    fn offered(&self, ev: &Event) -> Vec<usize> {
        let mut keys = Vec::with_capacity(3);
        if let Some(t) = &ev.target {
            keys.push((ev.kind, Attach::Target(t.clone())));
        }
        keys.push((ev.kind, Attach::Place(ev.place)));
        keys.push((ev.kind, Attach::Everywhere));
        keys.iter().flat_map(|k| self.by_kind.get(k).into_iter().flatten().copied()).collect()
    }

    fn record(&mut self, game_time: u64, event: &Event, actor: &str, outcome: Outcome) {
        if self.log.len() == LOG_SIZE {
            self.log.pop_front();
        }
        self.log.push_back(LogEntry { game_time, event: event.clone(), actor: actor.to_string(), outcome });
    }
}

fn actor_name(state: &GameState, ev: &Event) -> String {
    match ev.actor {
        Some(Actor::Player(id)) => state.players.get(&id)
            .map_or(format!("client {id}"), |p| p.core.name.clone()),
        None => "-".to_string(),
    }
}

/// Runs a listener call, catching a panic and timing it. None when it failed.
fn guarded<T>(ev: &Event, name: &'static str, f: impl FnOnce() -> T) -> (Option<T>, Option<Outcome>) {
    let started = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(f));
    let elapsed = started.elapsed();
    match result {
        Err(_) => {
            eprintln!("Event listener '{name}' failed on {:?} at {:?}; skipped", ev.kind, ev.place);
            (None, Some(Outcome::ListenerFailed(name)))
        }
        Ok(v) if elapsed > SLOW => {
            eprintln!("Event listener '{name}' took {} ms on {:?}", elapsed.as_millis(), ev.kind);
            (Some(v), Some(Outcome::ListenerSlow { name, ms: elapsed.as_millis() }))
        }
        Ok(v) => (Some(v), None),
    }
}

/// Asks every listener whether `ev` may happen. The first refusal wins, and
/// its reason is what the player is told. Kinds that cannot be refused are
/// always allowed.
pub fn allow(state: &mut GameState, ev: &Event) -> Result<(), String> {
    if !ev.kind.can_refuse() {
        return Ok(());
    }
    let now = state.clock.now();
    let who = actor_name(state, ev);
    let mut problems = Vec::new();
    let mut refusal = None;
    for i in state.events.offered(ev) {
        let listener = &state.events.listeners[i];
        let name = listener.name();
        let (verdict, problem) = guarded(ev, name, || listener.before(ev, state));
        problems.extend(problem);
        if let Some(Verdict::Refuse(reason)) = verdict {
            refusal = Some((name, reason));
            break;
        }
    }
    for p in problems {
        state.events.record(now, ev, &who, p);
    }
    match refusal {
        Some((by, reason)) => {
            state.events.record(now, ev, &who, Outcome::Refused { by, reason: reason.clone() });
            Err(reason)
        }
        None => Ok(()),
    }
}

/// Reports events that have happened. Listeners react in order; events they
/// raise wait in a queue and run after, never inside, the one that raised them.
pub fn happened(state: &mut GameState, events: impl IntoIterator<Item = Event>) {
    let mut queue: VecDeque<Event> = events.into_iter().collect();
    let mut handled = 0;
    while let Some(ev) = queue.pop_front() {
        let now = state.clock.now();
        let who = actor_name(state, &ev);
        if handled == MAX_CHAIN {
            eprintln!("Event chain stopped after {MAX_CHAIN} events at {:?}; {} dropped", ev.kind, queue.len() + 1);
            state.events.record(now, &ev, &who, Outcome::ChainStopped);
            return;
        }
        handled += 1;
        let mut problems = Vec::new();
        let mut actions = Vec::new();
        for i in state.events.offered(&ev) {
            let listener = &state.events.listeners[i];
            let mut act = Actions::default();
            let (done, problem) = guarded(&ev, listener.name(), || listener.after(&ev, state, &mut act));
            problems.extend(problem);
            if done.is_some() {
                actions.extend(act.0);
            }
        }
        for p in problems {
            state.events.record(now, &ev, &who, p);
        }
        state.events.record(now, &ev, &who, Outcome::Done);
        for action in actions {
            match action {
                Action::Message { to, text }            => deliver(state, to, text),
                Action::NpcSay { npc, place, text }     => crate::npcs::say(state, &npc, place, &text),
                Action::Remember { player, npc, topic } => crate::npcs::remember(state, player, &npc, topic, now),
                Action::Raise(next)                     => queue.push_back(next),
                practise @ Action::Practise { .. }      => crate::game::training::apply(state, practise),
            }
        }
    }
}

fn deliver(state: &mut GameState, to: Audience, text: String) {
    match to {
        Audience::Player(id) => state.push_outbox(id, text),
        // A line for a whole place is passing scene. Someone writing a
        // description is not watching, and holding such lines for them would
        // crowd direct messages out of their capped buffer.
        Audience::Place { place, except } => {
            let mut ids: Vec<u32> = state.players.iter()
                .filter(|(id, p)| p.core.location == place && Some(**id) != except)
                .filter(|(id, _)| !state.editing.contains_key(id))
                .map(|(id, _)| *id)
                .collect();
            ids.sort_unstable();
            for id in ids {
                state.push_outbox(id, text.clone());
            }
        }
    }
}

// --- Standard listeners ------------------------------------------------------

/// Tells the others in a place when someone comes or goes.
struct Presence;

impl Listener for Presence {
    fn name(&self) -> &'static str { "presence" }

    fn kinds(&self) -> &'static [EventKind] {
        &[EventKind::Arrive, EventKind::Leave, EventKind::Login, EventKind::Logout]
    }

    fn after(&self, ev: &Event, state: &GameState, act: &mut Actions) {
        let Some(Actor::Player(id)) = ev.actor else { return };
        let Some(p) = state.players.get(&id) else { return };
        let name = crate::color::escape_player_text(&p.core.name);
        let line = match (ev.kind, ev.route) {
            (EventKind::Arrive, Route::Exit(Direction::Up))   => format!("{name} arrives from above."),
            (EventKind::Arrive, Route::Exit(Direction::Down)) => format!("{name} arrives from below."),
            (EventKind::Arrive, Route::Exit(d))               => format!("{name} arrives from the {}.", way(d)),
            (EventKind::Arrive, Route::Inside)                => format!("{name} comes in from outside."),
            (EventKind::Arrive, Route::Outside)               => format!("{name} comes out from inside."),
            (EventKind::Arrive, Route::Unseen)                => format!("{name} appears."),
            (EventKind::Leave, Route::Exit(Direction::Up))    => format!("{name} goes up."),
            (EventKind::Leave, Route::Exit(Direction::Down))  => format!("{name} goes down."),
            (EventKind::Leave, Route::Exit(d))                => format!("{name} leaves {}.", way(d)),
            (EventKind::Leave, Route::Inside)                 => format!("{name} goes inside."),
            (EventKind::Leave, Route::Outside)                => format!("{name} goes outside."),
            (EventKind::Leave, Route::Unseen)                 => format!("{name} is gone."),
            (EventKind::Login, _)                             => format!("{name} arrives."),
            (EventKind::Logout, _)                            => format!("{name} leaves."),
            (EventKind::Talk, _)                              => return,
        };
        act.message(Audience::Place { place: ev.place, except: Some(id) }, format!("{line}\n"));
    }
}

fn way(d: Direction) -> &'static str {
    match d {
        Direction::North     => "north",
        Direction::South     => "south",
        Direction::East      => "east",
        Direction::West      => "west",
        Direction::NorthEast => "northeast",
        Direction::NorthWest => "northwest",
        Direction::SouthEast => "southeast",
        Direction::SouthWest => "southwest",
        Direction::Up        => "up",
        Direction::Down      => "down",
    }
}

/// The recent-event log for admins, newest last. An event can leave more
/// than one entry: one for each listener that failed or was slow, then one
/// for how it ended.
pub fn log_report(state: &GameState, count: usize) -> String {
    let log = &state.events.log;
    if log.is_empty() {
        return "No events yet.\n".to_string();
    }
    let skip = log.len().saturating_sub(count);
    let mut out = format!("{{W}}Last {} of {} log entries:{{/}}\n", log.len() - skip, log.len());
    for e in log.iter().skip(skip) {
        let who = crate::color::escape_player_text(&e.actor);
        let route = match e.event.route {
            Route::Exit(d) => format!(" {}", way(d)),
            Route::Inside  => " inside".to_string(),
            Route::Outside => " outside".to_string(),
            Route::Unseen  => String::new(),
        };
        let outcome = match &e.outcome {
            Outcome::Done                      => "done".to_string(),
            Outcome::Refused { by, reason }    => format!("{{Y}}refused by {by}:{{/}} {}",
                crate::color::escape_player_text(reason.trim_end())),
            Outcome::ChainStopped              => format!("{{R}}chain stopped at {MAX_CHAIN}{{/}}"),
            Outcome::ListenerFailed(name)      => format!("{{R}}listener {name} failed{{/}}"),
            Outcome::ListenerSlow { name, ms } => format!("{{Y}}listener {name} slow ({ms} ms){{/}}"),
        };
        let to = match &e.event.target {
            Some(Target::Npc(id)) => format!(" to {id}"),
            None                  => String::new(),
        };
        out.push_str(&format!("  {}  {:?}{route}{to}  {who}  {}  {outcome}\n",
            crate::clock::format_game_time(e.game_time), e.event.kind, place_label(e.event.place)));
    }
    out
}

fn place_label(place: PlayerLocation) -> String {
    match place {
        PlayerLocation::Area { zone_q, zone_r, area_id } => format!("area ({zone_q},{zone_r}) {area_id}"),
        PlayerLocation::Room { room_id } => format!("room {room_id}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{HexCoord, World};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn here() -> PlayerLocation { PlayerLocation::area(HexCoord::new(0, 0), 1) }
    fn there() -> PlayerLocation { PlayerLocation::area(HexCoord::new(0, 0), 2) }

    fn state() -> GameState {
        let mut s = GameState::new(World::new());
        s.add_player(1, "c-ash", "Ash", here());
        s.add_player(2, "c-brin", "Brin", here());
        s.add_player(3, "c-cato", "Cato", there());
        s
    }

    /// A listener for tests: records what it heard, refuses or panics on request.
    struct Probe {
        name:     &'static str,
        priority: i32,
        heard:    Rc<RefCell<Vec<String>>>,
        refuse:   Option<&'static str>,
        panic:    bool,
        raise:    bool,
    }

    impl Probe {
        fn new(name: &'static str, heard: &Rc<RefCell<Vec<String>>>) -> Self {
            Probe { name, priority: 0, heard: heard.clone(), refuse: None, panic: false, raise: false }
        }
    }

    impl Listener for Probe {
        fn name(&self) -> &'static str { self.name }
        fn kinds(&self) -> &'static [EventKind] { &[EventKind::Leave, EventKind::Arrive] }
        fn priority(&self) -> i32 { self.priority }
        fn before(&self, ev: &Event, _: &GameState) -> Verdict {
            self.heard.borrow_mut().push(format!("{} before {:?}", self.name, ev.kind));
            if self.panic { panic!("probe failure"); }
            match self.refuse {
                Some(r) => Verdict::Refuse(r.to_string()),
                None    => Verdict::Allow,
            }
        }
        fn after(&self, ev: &Event, _: &GameState, act: &mut Actions) {
            self.heard.borrow_mut().push(format!("{} after {:?}", self.name, ev.kind));
            if self.panic { panic!("probe failure"); }
            if self.raise {
                act.raise(ev.clone());
            }
        }
    }

    #[test]
    fn others_in_the_place_see_comings_and_goings() {
        let mut s = state();
        happened(&mut s, [
            Event::player(EventKind::Leave, 1, here()).by(Route::Exit(Direction::North)),
            Event::player(EventKind::Arrive, 1, there()).by(Route::Exit(Direction::South)),
        ]);
        let out = s.take_outbox();
        assert_eq!(out, vec![
            (2, "Ash leaves north.\n".to_string()),
            (3, "Ash arrives from the south.\n".to_string()),
        ], "the mover hears neither");
    }

    #[test]
    fn every_kind_of_coming_and_going_has_its_line() {
        let cases = [
            (EventKind::Arrive, Route::Exit(Direction::Up),   "Ash arrives from above.\n"),
            (EventKind::Arrive, Route::Exit(Direction::Down), "Ash arrives from below.\n"),
            (EventKind::Arrive, Route::Inside,                "Ash comes in from outside.\n"),
            (EventKind::Arrive, Route::Outside,               "Ash comes out from inside.\n"),
            (EventKind::Arrive, Route::Unseen,                "Ash appears.\n"),
            (EventKind::Leave,  Route::Exit(Direction::Up),   "Ash goes up.\n"),
            (EventKind::Leave,  Route::Exit(Direction::Down), "Ash goes down.\n"),
            (EventKind::Leave,  Route::Inside,                "Ash goes inside.\n"),
            (EventKind::Leave,  Route::Outside,               "Ash goes outside.\n"),
            (EventKind::Leave,  Route::Unseen,                "Ash is gone.\n"),
            (EventKind::Login,  Route::Unseen,                "Ash arrives.\n"),
            (EventKind::Logout, Route::Unseen,                "Ash leaves.\n"),
        ];
        for (kind, route, line) in cases {
            let mut s = state();
            happened(&mut s, [Event::player(kind, 1, here()).by(route)]);
            assert_eq!(s.take_outbox(), vec![(2, line.to_string())], "{kind:?} {route:?}");
        }
    }

    #[test]
    fn a_refusal_stops_at_the_first_listener_that_refuses() {
        let mut s = state();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut guard = Probe::new("guard", &heard);
        guard.refuse = Some("A guard blocks the gate.\n");
        s.events.register(Box::new(guard));
        s.events.register(Box::new(Probe::new("later", &heard)));
        let leave = Event::player(EventKind::Leave, 1, here());
        assert_eq!(allow(&mut s, &leave), Err("A guard blocks the gate.\n".to_string()));
        assert_eq!(*heard.borrow(), vec!["guard before Leave"], "no one after the refusal is asked");
        let last = s.events.log.back().unwrap();
        assert_eq!(last.outcome, Outcome::Refused { by: "guard", reason: "A guard blocks the gate.\n".into() });
    }

    #[test]
    fn arrivals_cannot_be_refused() {
        let mut s = state();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut guard = Probe::new("guard", &heard);
        guard.refuse = Some("No.");
        s.events.register(Box::new(guard));
        assert_eq!(allow(&mut s, &Event::player(EventKind::Arrive, 1, here())), Ok(()));
        assert!(heard.borrow().is_empty(), "not even asked");
    }

    #[test]
    fn listeners_run_by_priority_then_registration() {
        let mut s = GameState::new(World::new());
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut late = Probe::new("late", &heard);
        late.priority = 10;
        s.events.register(Box::new(late));
        s.events.register(Box::new(Probe::new("first", &heard)));
        s.events.register(Box::new(Probe::new("second", &heard)));
        let mut early = Probe::new("early", &heard);
        early.priority = -5;
        s.events.register(Box::new(early));
        happened(&mut s, [Event::new(EventKind::Arrive, None, here())]);
        assert_eq!(*heard.borrow(), vec!["early after Arrive", "first after Arrive", "second after Arrive", "late after Arrive"]);
    }

    #[test]
    fn a_failing_listener_is_skipped_and_logged() {
        let mut s = state();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut broken = Probe::new("broken", &heard);
        broken.panic = true;
        broken.priority = -1;
        s.events.register(Box::new(broken));
        let leave = Event::player(EventKind::Leave, 1, here()).by(Route::Exit(Direction::North));
        assert_eq!(allow(&mut s, &leave), Ok(()), "a broken listener does not refuse");
        happened(&mut s, [leave]);
        assert_eq!(s.take_outbox(), vec![(2, "Ash leaves north.\n".to_string())], "the others still run");
        let failures = s.events.log.iter().filter(|e| e.outcome == Outcome::ListenerFailed("broken")).count();
        assert_eq!(failures, 2, "once before, once after");
    }

    #[test]
    fn a_chain_that_feeds_itself_is_stopped() {
        let mut s = GameState::new(World::new());
        let heard = Rc::new(RefCell::new(Vec::new()));
        let mut echo = Probe::new("echo", &heard);
        echo.raise = true;
        s.events.register(Box::new(echo));
        happened(&mut s, [Event::new(EventKind::Arrive, None, here())]);
        assert_eq!(heard.borrow().len(), MAX_CHAIN, "each raised event ran once, up to the limit");
        assert_eq!(s.events.log.back().unwrap().outcome, Outcome::ChainStopped);
    }

    #[test]
    fn raised_events_run_after_the_one_that_raised_them() {
        struct Raiser;
        impl Listener for Raiser {
            fn name(&self) -> &'static str { "raiser" }
            fn kinds(&self) -> &'static [EventKind] { &[EventKind::Login] }
            fn after(&self, ev: &Event, _: &GameState, act: &mut Actions) {
                act.raise(Event { kind: EventKind::Arrive, ..ev.clone() });
                act.message(Audience::Player(9), "login done\n");
            }
        }
        let mut s = state();
        s.events.register(Box::new(Raiser));
        happened(&mut s, [Event::player(EventKind::Login, 1, here())]);
        let texts: Vec<String> = s.take_outbox().into_iter().map(|(_, t)| t).collect();
        assert_eq!(texts, vec!["Ash arrives.\n", "login done\n", "Ash appears.\n"]);
    }

    #[test]
    fn the_log_keeps_the_most_recent_events() {
        let mut s = GameState::new(World::new());
        for _ in 0..LOG_SIZE + 5 {
            happened(&mut s, [Event::new(EventKind::Arrive, None, here())]);
        }
        assert_eq!(s.events.log.len(), LOG_SIZE);
        let report = log_report(&s, 3);
        assert!(report.starts_with("{W}Last 3 of 200 log entries:{/}\n"), "{report}");
        assert_eq!(report.lines().count(), 4);
        assert!(report.contains("Arrive  -  area (0,0) 1  done"), "{report}");
    }

    #[test]
    fn the_log_keeps_the_name_the_actor_had_at_the_time() {
        let mut s = state();
        happened(&mut s, [Event::player(EventKind::Logout, 1, here())]);
        s.players.remove(&1);
        s.add_player(1, "c-dana", "Dana", here());
        let report = log_report(&s, 1);
        assert!(report.contains("Logout  Ash"), "{report}");
    }

    #[test]
    fn players_writing_a_description_are_not_sent_place_lines() {
        let mut s = state();
        s.editing.insert(2, Vec::new());
        happened(&mut s, [Event::player(EventKind::Login, 1, here())]);
        assert!(s.take_outbox().is_empty() && s.held.is_empty());
    }

    #[test]
    fn an_empty_log_says_so() {
        assert_eq!(log_report(&GameState::new(World::new()), 10), "No events yet.\n");
    }
}
