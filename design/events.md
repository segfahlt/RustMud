# Events

Status: **Draft**, with the first slice of the event core built (see
"Built so far" at the end).

Events are how the world notices things and reacts to them. They work at two
scales, on one system:

- **Action events.** Small and immediate: a player arrives, says something,
  picks something up, opens a door. They happen inside a command.
- **World events.** Things that happen to the world: celestial events,
  weather, migrations, invasions. They last game hours to real days, move
  through phases, and change how the world looks and behaves while they run.

World events are flavour, not challenges. They have no goals, counters,
scores or rewards. Players may react to one (shelter from a storm, fight off
creatures that come with it), but the event runs its course regardless.

NPC behaviour (`npcs.md`), fixtures (`fixtures.md`), area evolution
(`game-clock.md`) and, later, builder scripts all sit on top of this system.
It has to be dependable, because almost everything in the world will run
through it.

---

## Principles

1. **One path.** Every change to the world is reported as an event, through one
   dispatch function. Commands say what happened; listeners decide what
   follows. Commands move onto this path gradually: movement and the new NPC
   commands first, others as they are touched.
2. **Before and after.** Each action event has a *before* moment, where a
   listener may refuse it with a reason, and an *after* moment, where
   listeners react. A refusal stops the action and nothing in it happens.
3. **Queue, never recursion.** Events raised while handling an event go on a
   queue and run once the current one is done. Each command has a limit on
   how many events it may cause. Hitting the limit stops the chain and is
   logged, so two listeners that trigger each other cannot hang the game.
4. **Fixed order.** Listeners run in a fixed order: by priority, then by the
   order they were registered. The same input always gives the same result.
5. **Failures stay contained.** A listener that errors or runs too long is
   logged and skipped. The action goes on as if that listener were absent.
   A broken script never breaks the command it is attached to.
6. **Game time, seeded chance.** Listeners read time from the game clock and
   draw chance from the game's random source, never from the system directly.
   Tests can set both and get the same result every run.
7. **World events survive restarts.** Their state is saved with the world and
   resumes on startup. Each event says what happens to time missed while the
   server was down.
8. **Visible.** Recent events are kept in a ring buffer that admins can read.
   Every running world event can be inspected: phase, time left, scope.
9. **Cheap when idle.** Listeners are indexed by event kind and by where they
   listen, so an event only visits listeners that could care. Nothing scans
   every thing in the world.

---

## Action Events

### Kinds

| Event | Carries | Before can refuse? |
|---|---|---|
| `Arrive` | who, place, from direction | no (refuse `Leave` instead) |
| `Leave` | who, place, direction | yes: a guard blocks the gate |
| `Say` | who, place, channel, text | yes: a silence effect |
| `Talk` | who, NPC, text (empty for a greeting) | yes: an NPC who won't speak |
| `Get` / `Drop` / `Put` / `Give` | who, item, from, to | yes: a cursed item |
| `Open` / `Close` | who, thing | yes: a locked door |
| `Use` / `Eat` / `Drink` / `Read` | who, item | yes |
| `Wear` / `Remove` | who, item, slot | yes |
| `Login` / `Logout` | who, place | no |
| `Spawn` / `Despawn` | creature or NPC, place | no |
| `Hour` | the new game hour | no |
| `Day` | the new game day | no |
| `WorldEvent` | event id, phase, start or end | no |

Combat events (`Attack`, `Hit`, `Death`) are added with combat.

### Who hears an event

An event at a place is offered, in this order, to listeners attached to:

1. the thing acted on (the item, fixture, or NPC)
2. the actor
3. everything else in the place: fixtures, items, NPCs, creatures
4. the place itself (room or area)
5. the zone, or the building
6. running world events whose scope includes the place
7. global systems (evolution traffic, GMCP, the event log)

`Hour` and `Day` go to world events and global systems, and to anything that
asked for them by name.

### Sketch

```rust
pub struct Event {
    pub kind:   EventKind,      // Arrive, Get, Say, ...
    pub actor:  Option<Actor>,  // player, NPC, or creature
    pub place:  PlayerLocation,
    pub target: Option<Thing>,  // item instance, fixture, NPC, player
    pub data:   EventData,      // text, direction, slot, topic, ...
}

pub enum Verdict { Allow, Refuse(String) }

pub trait Listener {
    fn before(&self, ev: &Event, world: &GameState) -> Verdict { Verdict::Allow }
    fn after(&self, ev: &Event, world: &GameState, act: &mut Actions) {}
}
```

Listeners do not change the world directly. They ask for **actions**, which
the dispatcher applies in order once the listener returns.

### Actions

The vocabulary listeners use, and later the scripting API:

| Action | Example |
|---|---|
| Message a player, a place, a zone, everyone | "The ground shudders." |
| NPC or creature says, emotes, moves | Priya: "Watch the road." |
| Give, take, create, or destroy an item | Old Jory hands over a water filter |
| Set a fixture's state | The gate closes |
| Spawn or remove a creature or NPC | Invaders appear at the treeline |
| Add or remove a description line on a place | "Ash drifts down from a darkened sky." |
| Set a flag (on a place, an NPC, or a player) | met_old_jory = true |
| Raise another event | `WorldEvent` phase change |
| Schedule something later (game time) | in 2 game hours, the hatch reopens |

---

## World Events

### Definitions

One file per world event in `data/events/<id>.json`.

```json
{
  "id": "eclipse_of_the_eye",
  "name": "Eclipse of the Eye",
  "kind": "celestial",
  "scope": { "kind": "global" },
  "trigger": { "kind": "schedule", "every_days": 30, "at_hour": 14 },
  "missed_time": "skip",
  "phases": [
    { "id": "dimming",  "hours": 1,
      "on_start": [ { "message": "outdoors", "text": "The light thins. The Eye's corona flares along one edge." } ],
      "place_line": { "outdoors": "The light has an odd, thin quality." } },
    { "id": "totality", "hours": 2,
      "on_start": [ { "message": "outdoors", "text": "Darkness falls over the land in the middle of the day." } ],
      "place_line": { "outdoors": "The Eye hangs black, ringed with white fire." },
      "modifiers": { "creature_activity": 1.5 } },
    { "id": "return",   "hours": 1,
      "on_start": [ { "message": "outdoors", "text": "A rim of light returns to the Eye." } ] }
  ],
  "cooldown_days": 25
}
```

| Field | Meaning |
|---|---|
| `kind` | `celestial`, `invasion`, `campaign`, `weather`, or `custom`. For listing and filtering. |
| `scope` | `global`, a list of zones, a building, or single places. |
| `trigger` | What starts it: see below. |
| `phases` | In order. Each has a length in game hours, actions on start and end, its own listeners, place lines, and modifiers. |
| `missed_time` | After a restart: `skip` (jump to where it should be now) or `replay` (run the missed phase changes in order). |
| `cooldown_days` | Minimum game days before it can start again. |
| `overlap` | Which other events it may run alongside. |

### Scripts in world events

Scripting is expected to drive most world events. The data form above covers
simple ones (an eclipse: phases, lines, a modifier). Anything with behaviour
(creatures that move with a migration, a storm that tears down an awning,
NPCs who react) is written as script:

- An event can name a script for the whole event, for a phase's start and
  end, or as a listener while a phase runs:
  `"on_start": { "script": "migration_start" }`.
- Scripts get the same action events and the same actions as everything else,
  plus the event's own phase and scope.
- An event can be defined entirely in script, with only `id`, `name`,
  `kind`, `scope` and `trigger` in data, so builders can write new events
  online without a server change.

### Triggers

| Trigger | Example |
|---|---|
| Schedule on the game clock | Every 30 game days at 14:00 |
| Condition | When three areas in a zone reach the Trail stage |
| Chance | Each game day, a 5% chance |
| Another event ending | A storm's end starts a migration |
| An admin | `event start eclipse_of_the_eye` |

Only the world and admins start world events. Players never start one
directly. What they do can still lead to one through a condition (traffic
wearing in a trail), but the world decides when.

### How the world shows it

- **Place lines.** A phase can add a line to places in scope, as the
  evolution stage line does now. Players see it in the description.
- **Modifiers.** Numbers other systems read: creature generation rates,
  travel conditions. Systems ask for the current value instead of being
  edited by the event.

### Coherence

Coherence is regional: a density that varies by place, highest at Precursor
ruins and inland (`lore/coherence-field.md`). There is no global level.

World events do not change Coherence density and are not started or shaped by
it. The two are separate systems. (Decided 2026-12-06. Triggering events from
regional Coherence may be reconsidered later; changing Coherence from events
is not planned.)
- **Announcements.** To everyone, a zone, or players outdoors. Delivered as
  text and over GMCP.
- **NPCs know.** Written topics can depend on running events, and the AI
  prompt lists running events in the NPC's area.
- **`events` command.** Lists the events running where you are.
- **GMCP.** See below.

### GMCP

World events go to clients in their own package, `RustMud.Event`, for clients
that ask for it (`Core.Supports.Set ["RustMud.Event 1"]`). The prefix follows
Iron Realms' `IRE.*`: game-specific packages carry the game's name. Mudlet and
Smudgy pass any package to scripts, so a client can show a status window,
timers, or play a sound without parsing text.

| Message | When | Data |
|---|---|---|
| `RustMud.Event.List` | Login, on request, and when the client adds the package | `[{ id, name, kind, phase, phase_name, ends_in }]` |
| `RustMud.Event.Start` | An event starts in scope | `{ id, name, kind, phase, phase_name, ends_in }` |
| `RustMud.Event.Phase` | A phase changes | `{ id, phase, phase_name, ends_in, text }` |
| `RustMud.Event.End` | It ends | `{ id }` |

`ends_in` is in game minutes.

Client to server: `RustMud.Event.Request` returns `RustMud.Event.List`.

Rules:

- A player is only told about events whose scope includes where they are.
  Moving into or out of scope sends `Start` or `End`.
- Only what the text game shows. Hidden events and future phases are never
  sent.
- Raw action events are not sent. What they show is already covered by the
  existing packages: `Room.AddPlayer`, `Char.Items.Add` and `Remove`,
  `Comm.Channel.Text`, `Room.Info`.
- Announcements go out as text and as `Comm.Channel.Text` on an `event`
  channel, so they land in a client's chat window.
- Later, events can carry sounds (`Client.Media.Play`, the Mudlet media
  protocol) once there are sound files to serve.

### State and persistence

- Running world events are saved in the world save on each change of phase
  and with the autosave.
- An event can leave a lasting mark through the actions on its last phase
  (a fixture's state, an area's stage). Those are written to the world's own
  data, so they outlast the event.

### Admin commands

| Command | Does |
|---|---|
| `event list` | Definitions, with running ones marked |
| `event status <id>` | Phase, time left, scope |
| `event start <id>` / `event stop <id>` | Start or end now |
| `event phase <id> <phase>` | Jump to a phase, for testing |
| `event log` | The recent action-event ring buffer |

---

## Scripts

A builder script is a listener and a set of actions written in a scripting
language, attached to a thing through a `scripts` field in its data or by an
online editor. Scripts get the same events, the same before and after
moments, and the same actions as built-in listeners. Nothing below this line
needs to change to add them.

### Written online

Scripts are written and changed in the game through OLC, never coded into the
server and deployed. They are stored as world data, so a new script or a fix
is live without a rebuild or a restart. That needs:

- An in-game editor for scripts, with a syntax check on save.
- A test mode: run a script against yourself without other players seeing it.
- Versions: each save is kept, and an admin can roll back to an earlier one.
- Errors reported to the author (and logged), never to players.

### Quests are scripts

There is no separate quest system. A quest is a script: it starts from an NPC
conversation or an event, watches action events for its steps (picking up an
item, reaching an area, giving something to an NPC), and acts when they
happen. The script engine provides what quests need, for any script to use:

- **Per-player state that is saved.** A script can keep values on a player
  (`maren_marker.step = 2`) that persist in the player's save and are deleted
  with the character.
- **A quest log.** Calls that put an entry in the player's journal, update
  its current step text, and mark it done or failed. Players read it with a
  `quests` command, and GMCP clients get it as a package. The game owns how
  the log looks, so every quest presents the same way.
- **NPC histories.** Scripts can read and add facts to an NPC's history with
  a player (`npcs.md`), so Maren remembers who found the marker.
- **Conditions players can see** before accepting: "needs the Medicine
  profession", "after helping Old Jory".

### Still to choose

- The language. Rhai is made for embedding in Rust and limits how much work a
  script can do. Lua is familiar to MUD builders and Mudlet users.
- Who may write scripts: the builder permission, perhaps with an approval step
  for scripts that give items.
- Limits on time and memory per script run.

---

## Build Order

1. **Event core.** Event types, dispatch, the queue and its limit,
   before and after, listener index, contained failures, the event log.
   Movement and login fire events. Tests for each principle above.
2. **NPCs** (`npcs.md`) as the first listeners.
3. **World event engine.** Definitions, the scheduler on the clock tick,
   phases, place lines, modifiers, persistence, admin commands, the `events`
   command. First event: a celestial one, which the data form covers.
4. **Scripting**, with world events as its first big user: script hooks in
   event definitions, then events defined wholly in script.
5. **Remaining commands** move onto events as they are touched.
6. **Invasions** after combat exists (roadmap phase 3).

## Open Questions

- Quests are scripts (decided 2026-12-06, may be revisited). How the quest
  log looks and what the GMCP package carries is still to design.

## Built so far

The first slice of the event core (`src/events.rs`, 2026-12-07):

- **Kinds:** `Arrive`, `Leave`, `Login`, `Logout`, `Talk`. `Leave` and
  `Talk` can be refused.
- **Path:** every player move (walking, entering a building, leaving one,
  admin teleport) goes through one helper: ask `Leave` whether it may happen,
  move, then report `Leave` and `Arrive`. Each move carries its route: by an
  exit (with its direction), inside, outside, or unseen (teleport, login,
  logout). Nothing may refuse a teleport, since it is an admin's way out of
  anywhere, and a teleport to where the admin already stands raises nothing.
- **Logins:** only a player choosing a character (or finishing a new one)
  raises `Login`. A takeover by a second connection, and players re-attached
  after a game restart or a gateway reconnect, raise nothing, because nobody
  came or went.
- **Listeners** are indexed by kind and by what they are attached to: one
  thing (an NPC so far), one place, or everywhere. An event is offered to
  those attached to its target first, then its place, then everywhere; within
  each, by priority, then by registration order. They read the game state but cannot change it: they return actions.
  The actions so far are a message (to one player, or to everyone in a place
  but one), an NPC speaking, an NPC remembering a talk, a player exercising a
  skill (`game::training`, 2026-12-09), and raising another event.
- **Queue and limit:** raised events wait their turn. A chain stops after 64
  events (`MAX_CHAIN`) and the stop is logged. The limit is per chain rather
  than per command, which guards against the same loops.
- **Contained failures:** a listener that panics is skipped and logged; the
  action goes on. A listener slower than 20 ms is logged, not stopped. Real
  time limits arrive with scripts, which run in an interpreter that can be
  interrupted.
- **Log:** the last 200 log entries are kept for the admin command
  `eventlog [count]`. An event leaves one entry for how it ended (done,
  refused, chain stopped) and one more for each listener that failed or was
  slow. Each entry keeps the actor's name as it was then, since client ids are
  reused.
- **First listener, `presence`:** the others in a place see someone come and
  go: "Ash arrives from the south." and "Ash leaves north.", "Ash goes
  inside." and "Ash comes in from outside." (and the reverse) for buildings,
  "Ash appears." and "Ash is gone." for a teleport, "Ash arrives." and "Ash
  leaves." for login and logout. Players writing a description in `describe
  edit` are not sent these lines, so passing traffic can't crowd direct
  messages out of their held buffer.

Not yet: the other kinds in the table above, the remaining actions, game time and seeded chance
handed to listeners, and moving area traffic onto `Arrive`.

