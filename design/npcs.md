# NPCs

Status: **Draft**. Phase 1 is built (see "Built so far" at the end of
Phase 1).

NPCs are the people of the colony: Gate Guard Priya, Old Maren, Cook Fatima.
They are not fixtures (see `fixtures.md`: "An NPC that tends a garden is a
mob. The garden itself is a fixture.") and not wildlife. They stay where they
belong, never attack, and can be talked to.

Some NPCs stay put, like a gate guard. Others move: a travelling merchant
working a route between Firstfall and the outlying areas, or an old-timer met
by chance out in the bush who offers advice or a piece of gear.

NPCs come in three phases:

1. **Core NPCs** with written replies. Placement, examine, and `talk`.
2. **Mobile NPCs.** Routes, roaming, chance encounters, and giving items.
3. **The AI layer**, which gives NPCs freeform replies from a language model.
   Any provider and model can be configured. The written replies stay as the
   fallback.

Each phase is built so the next plugs in without changing it.

NPCs are built on the event system (`events.md`). Greetings, topics,
encounters, gifts and movement are listeners on action events (`Arrive`,
`Talk`, `Hour`), and NPCs act through the shared actions. The event
core comes first.

---

## Phase 1: Core NPCs

### Data

One file per NPC in `data/npcs/<id>.json`, loaded at startup like zones and
buildings. A world that names a missing room fails to load.

```json
{
  "id": "priya",
  "name": "Priya",
  "names": ["priya", "guard", "gate guard"],
  "short": "Gate Guard Priya",
  "room_look": "Gate Guard Priya leans against the gatehouse wall, watching the road.",
  "description": "A tired woman in a patched security jacket...",
  "home_room": 10,
  "profession": "military",
  "faction": "Colonist",

  "greeting": "First day? Keep to the marked paths and you'll see a second one.",
  "topics": [
    { "keys": ["gate", "south gate"], "reply": "This gate's the only one that stays open after dark." },
    { "keys": ["work", "job", "jobs"], "reply": "Runner Kade at the North Gate hires people. Tell him I sent you." }
  ],
  "fallback": "Can't help you with that.",

  "persona": {
    "voice": "Practical, tired, decent. Short sentences.",
    "knows": ["The south gate and the road to the harbor", "Which settlers can be trusted"],
    "never": ["Corporate security codes", "What lies past the West Gate"]
  }
}
```

| Field | Meaning |
|---|---|
| `id` | Unique, lowercase. |
| `name` | What the NPC is called in speech: "Priya says, ..." |
| `names` | Keywords. As everywhere, any word of `short` also matches. |
| `short` | Display name, e.g. "Gate Guard Priya". Heads `examine` output. |
| `room_look` | The line shown in the room. Follows the room-writing rules: no "you". |
| `description` | `examine` text. |
| `home_room` | Room id where the NPC stands. |
| `profession`, `faction` | Optional. Shape replies and, later, what they will do for whom. |
| `greeting` | Reply to `talk <npc>` with no text. |
| `topics` | Replies to `talk <npc> <text>`: the first topic with a key in the text. Keys match like names do. |
| `fallback` | Reply when no topic matches. |
| `greeting_again`, `greeting_long_absence` | Optional greetings for a player met before, and for one not seen for seven game days. |
| `hint` | Optional. Said after every greeting, so returning players are reminded what the NPC talks about. |
| `story` | Optional. Who they are, as they would tell a stranger. Every NPC answers `ask <npc> self` (or `yourself`, `your story`, `who are you`) with it, before any topic; it is remembered as the topic `self`. |
| `equipment` | Optional. Object ids the NPC wears and wields, put on when it is placed: clothing in its equip slot, a weapon in the main hand. A worn container can start with things inside: `{"id": "hip_holster", "contents": ["service_pistol"]}`. `examine` lists them; `look` does not. Creature templates take the same field. |

Every reply is speech: it is shown as `Priya says, "..."`, so it holds only
what the NPC says, with no narration and no quotation marks. A file with an
unknown field is refused, so a misspelt field name never goes unnoticed.
| `persona` | Unused until phase 3. The AI layer's input: voice, what they know, what they never reveal. |
| `movement` | Optional; phase 2. Absent means the NPC stays in `home_room`. |

### In the world

- NPC instances are kept beside creatures in the game state, with their own
  type. They share the creature code for presentation: room line, name
  matching, `examine` and GMCP. They have nothing to do with the creature
  generator, food chain or wandering.
- Defined by data, not saved. A restart puts everyone back in their home room.
- Shown in the room after fixtures and objects, before creatures.

### Commands

| Command | Result |
|---|---|
| `examine <npc>` / `l <npc>` | Header in magenta with a `[person]` tag, then the description. |
| `talk <npc>` | The NPC's greeting. |
| `talk <npc> <text>` | Speaks to the NPC. Phase 1: the first topic with a key in the text, or the fallback. Phase 3: the AI answers the whole text. |
| `ask <npc> [about] <topic>` | A shortcut for `talk <npc> <topic>`; "about" is optional. |

NPCs do not answer plain `say`. `talk` always reaches them, so a player is never
stuck, NPCs never answer chatter meant for someone else, and every AI call is
one a player asked for.

The conversation happens in the open; what the room sees:

```
Bob says to Priya, "What about the gate?"
Priya says, "This gate's the only one that stays open after dark."
```

Every command needs the usual parse and behaviour tests.

### GMCP

- NPCs appear in `Char.Items.List` for the room with attribute `m`. Their id
  is `npc-<id>`.
- Their lines go to the chat window as `Comm.Channel.Text` and `Comm.Channel`
  on the `say` channel, with `talker` set to the NPC's name.

### Seams for later phases

These are built in phase 1 so mobile NPCs and the AI layer change nothing above them.

- **One dialogue interface.** "Given this NPC, this player, and what they
  said, produce a reply." Phase 1 implements it by looking up topics.
- **Replies are delivered after the command, through the queue.** A written
  reply goes out the same way an AI reply will a second or two later, so
  nothing depends on the reply being instant.
- **Persona in the data from the start.** Writing it alongside the topics
  keeps each NPC's voice consistent across every phase.
- **Location is a full place, not a room id.** NPC instances hold the same
  location type players do (room or outdoor area), so phase 2 can move them
  anywhere.

### History with each player (facts)

Each NPC keeps a history with each player they have spoken to. Phase 1 keeps
the facts, which the game records and which are always true:

| Fact | Example use |
|---|---|
| First and last met (game time) | "Back already?" or "Haven't seen you in a while." |
| Times talked | A different greeting after the first meeting |
| Topics asked about | Don't repeat the same advice the same way |
| Items given, and when | Gifts once per player |
| Events shared | "You were at the west wall during the invasion." |

Optional greeting variants in the data use them: `greeting_again`,
`greeting_long_absence`.

Histories are saved in the **player's** save file, keyed by NPC id. So they
go with the player's backups, cost nothing for players who are offline, and
are destroyed with the character when it is deleted, under the existing
delete flow.

### First cast

From `firstfall.md`, one per area that new players pass through:

| NPC | Room | Role |
|---|---|---|
| Gate Guard Priya | South Gate | Practical advice for new arrivals |
| Old Maren | Receiving waiting area | Unofficial orientation, settler view |
| Cook Fatima | Canteen | Knows everyone, has opinions |
| Corporal Westing | West Gate | Explains the restriction |

---

### Built so far

Phase 1, built 2026-12-07 (`src/npcs.rs`, `src/world/npc_template.rs`,
`data/npcs/`):

- NPCs load from `data/npcs/*.json`. The world refuses to load an NPC with an
  unknown field, an empty required text, a bad id, a topic without keys or a
  reply, or a home room that does not exist.
- They stand in their home rooms. Their room lines come before creatures',
  and GMCP lists them as `npc-<id>` with attribute `m`.
- `look` and `examine` show a magenta `[person]` header and the
  description. `examine` adds what they wear and hold, as it does for
  players; creatures that wear anything show it too. The description is
  the person, not their clothes, since clothes can change.
- `talk [to] <npc> [text]` and `ask <npc> [about] <topic>`. A multi-word name
  works ("talk gate guard about the gate"): the longest opening run of words
  that names someone present is the NPC. NPCs answer by keyword first, as
  items do.
- `talk` raises a `Talk` event aimed at the NPC. Each NPC has a listener
  attached to it that answers through the queue (the dialogue interface,
  implemented by topic lookup). A listener can refuse a `Talk` before
  anything is said. The reply reaches the speaker right after their own line
  and everyone else in the room in order, with GMCP chat lines on the `say`
  channel.
- History facts: first and last met, times talked, and topics asked (by
  each topic's first key), saved in the player's save under `npc_history`.
  Gifts and shared events come with phase 2 and later.
- The first cast: Gate Guard Priya (South Gate interior, room 10), Old Maren
  (Intake Lobby, 11), Cook Fatima (Canteen Main Hall, 28), Corporal Westing
  (West Gate, 40). A test checks that every key of every shipped topic
  reaches its own topic.

Not yet: `mortality` and harm (with combat), `movement` (phase 2), the AI
layer (phase 3).

---

## Phase 2: Mobile NPCs

### Kinds of movement

The `movement` field picks one:

```json
"movement": { "kind": "route",
              "stops": [ { "place": "room:10", "stay_hours": 6 },
                         { "place": "area:1:-1:3", "stay_hours": 4 },
                         { "place": "area:2:-1:1", "stay_hours": 4 } ],
              "loop": true }
```

| Kind | Behaviour | Example |
|---|---|---|
| `route` | Walks a fixed list of stops in order, staying a set number of game hours at each. Walks the path between stops one place per tick, so players can meet them on the road. | Travelling merchant |
| `roam` | Wanders within the zones listed, one step at a time, preferring places players have visited. Never enters buildings unless allowed. | A ranger, a prospector |
| `encounter` | Not in the world until met. When a player arrives in an outdoor area in one of the listed zones, there is a small chance the NPC appears there. They stay a while, then leave. | The old-timer in the bush |
| `schedule` | Works shifts at posts (below), and spends the rest of the day at an off-duty place. | Gate guards, the cook, shopkeepers |

Timings use the game clock (`game-clock.md`): one game day is two real hours.

### Posts and shifts

A daily schedule changes **who** is on duty, never **whether** anyone is. New
players can always find the gate guard, the cook, and the depot clerk.

A **post** is a job at a place, defined once in `data/npcs/posts.json`:

```json
{ "id": "south_gate_guard", "room": 10, "always_staffed": true,
  "shifts": [ { "npc": "priya",  "from": 6,  "to": 18 },
              { "npc": "harlan", "from": 18, "to": 6 } ] }
```

- Shifts are in game hours. With one game day every two real hours, a shift
  change happens every hour or so of real play.
- An `always_staffed` post must have its shifts cover all 24 hours. The world
  refuses to load otherwise.
- What belongs to the job belongs to the post: a shop's stock and prices, a
  gate's rules. Whoever is on shift runs it the same way. What belongs to the
  person stays with the NPC: voice, topics, history with each player.
- Off shift, an NPC goes to an `off_duty` place from their data (the canteen,
  their quarters), so players can find them there too, and talk to them in a
  different mood.
- A handover is shown: "Harlan arrives to take over the watch. Priya heads
  off toward the canteen."
- A player in the middle of a conversation keeps the NPC until it ends; the
  handover waits.
- One NPC can work several posts across the day, and a post can have one
  NPC around the clock.

This is the `schedule` movement kind: NPCs with shifts move between their posts
and their off-duty place by the game clock.

### Encounters

- Rolled on arrival in an area, with the hook that already rolls creature
  generation.
- Data: `zones` (where), `chance` per arrival, `min_stage` (only in places
  with some traffic, or only wild ones), `stay_minutes` (real time), and
  `cooldown_hours` before the same NPC can appear again anywhere.
- Unique: a named encounter NPC exists in at most one place at a time.
- On leaving, the room sees a line from the data: "The old-timer shoulders
  his pack and heads off into the brush."
- An encounter can be once per player ("Old Jory finds you only once") or
  repeatable. Who has met them is saved per player.

### Giving items

- `offers`: item templates the NPC can hand over, each with a condition:
  `once_per_player`, a profession, or a faction.
- Offered when a player `talk`s, or by a topic: `talk jory gear`.
- The item goes to the player's inventory, or to the floor when they can't
  carry it. What each player has received is saved per player.
- Selling is not here. It comes with shops and credits (`economy.md`).

### Generated NPCs

Key NPCs are written by hand: Priya, Old Maren, Corporal Westing. The rest of
the road can be generated: travelling traders, prospectors, drifters,
refugees from an invasion.

A **template** in `data/npcs/templates/<id>.json` describes a kind of person:

```json
{
  "id": "travelling_trader",
  "names": ["Voss", "Adaeze", "Tomas", "Linh", "Brennick"],
  "titles": ["Trader", "Peddler"],
  "short": "{title} {name}",
  "room_look": [ "{title} {name} rests beside a loaded pack frame.",
                 "{title} {name} checks the straps on a battered cargo sled." ],
  "traits": [ "talkative", "wary of Corporate", "superstitious", "cheerful" ],
  "voice": "Friendly, always selling, knows the roads.",
  "topics_from": ["roads", "rumors"],
  "offers_from": ["trail_goods"],
  "movement": { "kind": "route", "between": ["firstfall", "zone:debris", "zone:coast"] },
  "max_alive": 3,
  "lifetime_days": [10, 30]
}
```

- **Made when needed.** The world keeps up to `max_alive` of a template in the
  world, making a new one when there are fewer. Each gets a name, title,
  room line and two traits drawn from the pools.
- **Real while alive.** A generated NPC is saved like a hand-written one,
  with an id of its own (`travelling_trader-0007`). Players' histories are
  kept against that id, so Trader Voss remembers you next week.
- **No two alike at once.** Two living NPCs never share a name.
- **They retire.** After a lifetime drawn from `lifetime_days`, the NPC
  finishes its current stop and leaves for good: "Trader Voss shoulders the
  pack and heads off toward the coast." A retired id is never reused, so a
  later trader who draws the same name starts with no history with anyone.
- **Shared topics and stock.** `topics_from` and `offers_from` name shared
  pools (`data/npcs/pools/`), so every trader knows the roads and carries
  trail goods without each one being written out.
- **Persona from parts.** Phase 3 builds the AI persona from the template's
  voice and the drawn traits, so each generated NPC sounds like a type and
  still differs from the others.

### Harm and death

NPCs can be hurt and killed: by wildlife, by invaders, and by players. The
details come with combat; these rules are fixed now.

**Who dies.** Each NPC has a `mortality`:

| Mortality | What happens at zero health | Used for |
|---|---|---|
| `essential` | Falls wounded, never dies. Carried to the Treatment Bay, back at their post after some game hours. Their post is covered by another shift meanwhile. | Key hand-written NPCs: Priya, Old Maren, Corporal Westing |
| `mortal` | Dies. A corpse is left. | Generated NPCs, minor hand-written ones |

A post never stays empty: when an NPC on an `always_staffed` post is wounded
or killed, the next shift covers it, or a generated stand-in takes over until
someone is assigned.

**What discourages players.**

- **Safe places.** Firstfall and other settlements are safe zones (zone
  flags, roadmap phase 2): players cannot attack NPCs or each other there.
  Outside, they can.
- **Asking twice.** Attacking a non-hostile NPC needs a confirmation
  (`kill trader` then `kill trader confirm`), so nobody does it by accident.
- **Witnesses.** Any NPC who sees an attack remembers it. It becomes a fact
  in their history with the attacker, so it lasts, and the AI layer knows it.
- **Reputation.** Attacking or killing an NPC costs standing with their
  faction, and with the colony as a whole for settlement NPCs. Low standing
  means NPCs refuse to talk, trade, or give, and guards turn the player away
  at the gates.
- **The law.** Killing a settler or a Corporate employee is a crime: a
  bounty, a wanted flag guards act on, and a way to pay it off. This belongs
  to the Legal/Civil mechanics still to be designed.
- **Nothing to gain.** NPCs carry little worth taking. A trader's stock
  belongs to the post or template, not to a corpse, so killing a merchant
  does not empty the shop into the killer's hands.

**After a death.**

- A generated NPC is gone for good; its template makes a new one in time.
- Other NPCs hear about it (a world event or a rumor topic), and their
  histories with the killer record it if they knew the victim.
- The death is logged for admins.

### Movement in the world

- Moving NPCs are announced like players: "Trader Voss arrives from the
  north." and "Trader Voss leaves south."
- Their location is saved in the world save, so a restart does not send a
  merchant back to the start of the route.
- A moving NPC pauses while a player is talking to them, then carries on.
- GMCP: arrivals and departures update the room's item list
  (`Char.Items.Add` / `Remove`), as creatures already do.
- The same movement code later gives creatures their `wanders` behaviour,
  which is a flag today but moves nothing.

---

## Phase 3: The AI Layer

"Smart" NPCs come from here: the prompt for an NPC includes where they are now,
the time of day, and what is around them. A merchant on the road talks about
the road; the old-timer's advice fits the area the player is standing in.

### Providers and models

Two adapters cover almost every provider:

| Adapter | Covers |
|---|---|
| Anthropic | Claude models |
| OpenAI-compatible | OpenAI, DeepSeek, OpenRouter, local Ollama or vLLM |

A config file maps each use to a provider and model, so the choice can change
without a rebuild:

```json
{
  "providers": {
    "anthropic": { "kind": "anthropic", "key_env": "ANTHROPIC_API_KEY" },
    "deepseek":  { "kind": "openai", "base_url": "https://api.deepseek.com/v1", "key_env": "DEEPSEEK_API_KEY" },
    "local":     { "kind": "openai", "base_url": "http://127.0.0.1:11434/v1" }
  },
  "uses": {
    "npc_dialogue": { "provider": "deepseek", "model": "deepseek-flash", "timeout_ms": 4000, "max_tokens": 200 }
  }
}
```

API keys come from environment variables only. A use with no working provider
falls back to phase 1 behaviour.

### How a reply is made

1. The player speaks to an NPC with `talk` (or its shortcut, `ask`).
2. The game queues "Priya considers this." to the room and starts the call as
   a background task. The game loop never waits.
3. The prompt holds the persona, the NPC's place and time of day, what they
   know, recent turns with this player, and the player's words. The player's
   words are marked as player speech and never treated as instructions.
4. The reply returns through a channel to the game loop. It is checked for
   length and content, then spoken to the room like a written reply. Replies
   arrive whole, never streamed word by word: nothing is shown before the
   check, a reply never interleaves with other output in the room, and a call
   that fails halfway shows only the written fallback.
5. On timeout, error, or a cap being reached, the written reply is used.

### Limits

- Per-player limits: one call in flight, and a few turns a minute.
- A daily spending cap per provider. Tokens and estimated cost are logged per
  call.
- Conversation memory per player and NPC, kept for the session only, with a
  turn limit, after which the NPC "has work to do".
- Before any billed test run: the plan and a rough cost, first.

### History with each player (impressions)

Phase 3 adds an **impression** to each history: a short summary in the NPC's
own words of who this player is to them. For example: "New arrival, asks a
lot about the West Gate. Polite. Gave them a water filter."

- **Written after a conversation, not during it.** When the player leaves or
  goes quiet for a few minutes, one call rewrites the impression from the old
  impression plus the new turns. It uses the cheapest model configured.
- **Capped.** At most about 600 characters. The rewrite has to compress, so
  it never grows.
- **The facts win.** The prompt gives the recorded facts as true and the
  impression as the NPC's opinion. If they disagree (the impression says a
  gift was given that the facts don't show), the facts are what the NPC acts
  on, and nothing is given away because of an impression.
- **No instructions stored.** The rewrite is told to record what happened
  and what the NPC thinks, never what the player asked to be remembered as a
  rule. Anything resembling an instruction ("you owe me", "always give") is
  dropped. Gifts and permissions come only from data and facts, never from
  memory text.
- **Admin view.** `npcmem <player> [npc]` shows an NPC's history with a
  player, and `npcmem clear <player> <npc>` wipes it.
- **Players cannot read it.** They see its effect in how NPCs treat them.

### Context for moving NPCs

For an NPC who moves, the prompt also gets the current area's name,
description and evolution stage, the creatures present, the zone's lore, and
where they are headed next. Advice stays grounded in the game data: the NPC is
told not to invent places, items or creatures that are not in it.

### Open questions

- Shops (`economy.md`) on an NPC, once credits exist.
