# RustMud Roadmap

The goal is a fully-formed, highly robust MUD with a real economy, online world creation, and eventually LLM-driven variability. This document tracks the build phases and their status.

---

## Phase 1 — Foundation (complete)

Core architecture that everything else builds on.

- [x] World model: hex zones of outdoor areas, buildings of rooms, gateways between them, 10 directions
- [x] Gateway / game split — reboot without dropping connections
- [x] Session state machine: login → character select → playing
- [x] Account system with argon2id passwords
- [x] Multiple characters per account
- [x] Per-character permissions (player, remort, builder, monitor, dev, admin)
- [x] Bootstrap admin: first character gets Admin automatically
- [x] State save/restore: per-player files with backups, world save, 60 s autosave, crash-safe writes
- [x] Command registry: prefix matching, priority-based disambiguation, aliases
- [x] Admin commands: shutdown, reboot, reboot refresh
- [x] Zone data files (JSON), schema binary
- [x] Client protocol & safety: telnet NAWS + paging (`pref`), GMCP, permanent character delete, login throttling & per-IP connection caps

---

## Phase 2 — World & Characters

Making the world feel real and characters worth playing.

- [x] Objects: items that exist in rooms and can be picked up
- [x] Inventory: players carry items, `get`/`drop`/`inventory` commands, stacks, closeable containers (`open`/`close`, `put`/`get from`, `look in`)
- [x] Equipment: wear slots, `wield`/`equip` (alias `wear`)/`remove`/`equipment` commands; twelve slots incl. neck, back, waist, two rings and legs; worn containers; starter gear in `data/objects/` (2026-12-08)
- [x] Character creation: appearance sheet, profession, five personal Earth items, personal locker in Cargo Bay 3 with the profession kit
- [ ] Random character creation: option to generate a fully random character, plus a randomize option at each step of creation (idea, 2026-12-23)
- [ ] Character creation data chip knowledge categories: rename "biology" to "Kepler-442b Biology" or split into two separate chips (Earth Biology and Kepler-442b Biology) (idea, 2026-12-23)
- [x] Game clock (`time`) and traffic-driven area evolution (`areainfo`)
- [ ] Character stats (point-buy, HP and stamina, `score`, `stat`, `pointbuy` done 2026-12-08; growth and Eye stat effects to come): six stats by point-buy plus profession bonus, HP and stamina, the Eye stats (Attunement, Exposure, Friction, Composure, Scrutiny) (`design/player-stats.md`, draft)
- [ ] Skills (list, saving, starting skills, `skills`/`skill`, GMCP done 2026-12-08; gains to come): 58 skills open to all (no world locks), learned by practice, salvage, study (to 30) and teaching (to 30 below the teacher, 1 point per daily session); 700-point cap with raise/lower/lock; profession starting skills; `skills` and `skill` commands (`design/skills.md`, draft)
- No character levels or experience ladder: skills and crafting are the progression (decided 2026-12-08)
- [ ] `sethome` command (home_location field already wired in CharacterFile)
- [ ] `who` command: list online players
- [x] `score` command: display character info (`stat <name> raise|lower|lock` sets a stat's direction)
- [ ] Room descriptions: time-of-day variations, weather
- [ ] Zone flags: indoor/outdoor, safe, no-magic, etc.
- [ ] Speed walking: a string of moves in one command, e.g. `nneeseene`. Two options: guess when input looks like a path, or require a command such as `speed nneeseene`.
  - Guessing collides with real words and command prefixes: "news", "seen" and "sense" are made only of direction letters.
  - The name `sw` is already southwest, so it can't be the speed-walk command.
  - Diagonals (`ne`, `nw`, `se`, `sw`) are ambiguous inside a run: is "ne" north then east, or northeast? It needs a rule, or separators such as `n.e` or `ne,n`.
  - Counts such as `3n2e` are worth supporting.
  - Stop at the first refused move, and say where and why.
- [ ] Intro screen for brand-new players on first sign-in, skippable: the basics (history, why they are where they are, how to get going). Today a new character is just dropped in a room with nothing to orient them.

---

## Events, NPCs and World Events

See `design/events.md` and `design/npcs.md`.

- [ ] Event core: action events with before and after, one dispatch path, queue with a limit, contained failures, event log
  - [x] First slice: movement, login and logout events, `presence` listener (arrive/leave lines), `eventlog` (2026-12-07)
  - [x] `Talk` events and listeners attached to a thing or place (2026-12-07)
- [x] Core NPCs: placed from data, examine, `talk`, `ask`, history facts, first cast of four (2026-12-07)
- [ ] Mobile NPCs: routes, roaming, chance encounters, gifts
- [ ] World event engine: definitions, scheduler on the game clock, phases, place lines, modifiers, persistence, admin commands, `events`
- [ ] First world event: a celestial event
- [ ] Online scripting on the event system, written and edited through OLC; world events are its first big user
- [ ] Quests as scripts: saved per-player script state, a quest log (`quests` command and GMCP)
- [ ] NPC dialogue through the AI layer: see Phase 7
- [ ] Invasions (after combat)

---

## Phase 3 — Mobs & Combat

The danger that makes the world worth navigating.

- [x] Mob definitions in zone and building files (templates + spawn lists)
- [x] Procedural creature generation when players arrive in an area (`world/mob_gen.rs`)
- [ ] Mob spawning: respawn timers, max count per room
- [ ] Basic combat loop: initiative, attack/defend rolls, damage
- [ ] `kill` / `flee` commands
- [x] `scan` command: shows creatures in adjacent areas/rooms, name only (2026-12-23)
- [ ] `opt` command (player options/toggles): `opt` lists options, `opt autoloot` (auto `get corpse.*`), `opt autoskin` (auto `skin` after kill), etc. (idea, 2026-12-23)
- [ ] Pets & `tame` command: `animal_handling` (`WIS`/`CHA`) taming with life-stage bonus (juveniles easier), `INT 10+` breakouts as prickly companions that can wield gear, `memory`/trust, and coherence resistance (idea, 2026-12-23)
- [ ] Death handling: corpse left where the player fell; they wake in a clone at their cloning station with temporary stat loss and lower Composure; deeply attuned players can bring the dead back on the spot (`design/death.md`, draft)
- [ ] Mob loot tables
- [ ] Mob behavior flags: aggressive, assist, wanders
- [ ] Simple mob AI: wander, patrol, guard

---

## Phase 4 — Economy

The systems that make the world feel like a living place.

- [ ] **Currency**: gold coins (carried), bank accounts (per character), deposits/withdrawals
- [ ] **Shops**: static NPC vendors, buy/sell/list commands, item markup/markdown
- [ ] **Player vendor stands**: players rent a stand in a market room, set their own prices, items sell while offline
- [ ] **Auction system**: `auction <item> <min-bid>`, timed bidding, winner gets item, loser gold returned
- [ ] **Crafting**: recipes, component items, skill-gated
- [ ] **Loot economy balance**: drop rates, vendor prices tuned so gold has meaningful value

See `design/economy.md` for detailed design.

---

## Phase 5 — Social & Communication

Player-to-player interaction infrastructure.

- [x] `say` — room-local chat (also `whisper`)
- [x] `tell` — private message to a named player
- [x] `yell` — reaches neighbouring outdoor areas (only the current room indoors)
- [x] channels — `gossip`, `ooc`, `faction`
- [ ] `emote` / `pose` — freeform action text
- [x] `group` — party system (no shared XP: there are no levels); basic: invite, accept, leave, list
- [ ] `friends` list
- [ ] Message of the Day (MOTD) on login
- [ ] Display name — flair shown in place of the character name (who, room lines, chat), while the plain A–Z name stays the id, the file name and what commands such as `tell` match. Must keep the lookalike-letter protection and escape colour codes (idea, 2026-12-09)

---

## Phase 6 — Builder Tools & Online Creation (OLC)

Letting the world grow without redeploying.

- [ ] Builder permission gates a separate command set
- [ ] `redit` — room editor (name, description, flags, exits)
- [ ] `zedit` — zone editor (new zones, zone flags, respawn rates)
- [ ] `medit` — mob editor
- [ ] `oedit` — object/item editor
- [x] `goto` / `teleport` — admin teleport
- [x] `ofind`, `mobgen`, `areainfo`, `eventlog` — builder/dev inspection reports
- [ ] `stat room` / `stat mob` / `stat object` — inspect live world data
- [ ] Changes saved to JSON zone files in real time (no reboot needed)
- [ ] Version/diff tracking for zone edits

---

## Phase 7 — LLM / AI Integration

Using language models to make the world feel alive and variable. All AI work lives here. See `design/ai.md` (built) and `design/llm-integration.md` (wider plans).

**Built:**

- [x] AI layer core: Anthropic and OpenAI-compatible adapters, per-use provider and model in `data/world/ai.json`, background calls with timeout and fallback, per-player and daily limits, call logging (2026-12-06)
- [x] Character descriptions: written at creation from the appearance sheet, profession and personal items; `describe` with facts, `edit`, `redo`, `retry`, `accept`, `cancel` (2026-12-06)

**Planned:**

- [ ] NPC dialogue: `talk <npc> <text>` answered in character from the NPC's persona, history with the player and context (`design/npcs.md`, phase 3)
- [ ] Varied room descriptions: a base description in the zone file, with time-of-day, weather and event detail added
- [ ] Quest drafting: AI drafts quest scripts for a builder to review and edit through OLC (quests are scripts: `design/events.md`)
- [ ] Lore oracle: a `lore` or `think` command answered in character from a curated lore document
- [ ] Combat narration: varied prose for attacks and deaths instead of fixed templates
- [ ] Moderation of player-written text (vendor stand names and the like) before it is saved
- [ ] In-MUD `bot` command / AI harness: pass prompts from inside the game to a model that can help do work in the MUD (initially for admins/builders, potentially extensible later). Needs multi-turn messages + tool calling in `src/ai.rs` (bypassing `clean_reply`'s description rules), a bounded tool-call loop with cancel (`bot stop`), and execution strictly under the invoking player's permissions. Revisit with concrete requirements before designing (audience/permissions, read-only vs. write/OLC tools, step/token caps, interaction with `tools/mudplay/`). (idea, 2026-12-22)

**Settled:**

- Replies arrive whole, never streamed.
- Provider and model are chosen per use in `ai.json`.
- Players' text goes into prompts as material, never as instructions.

**Open questions:**

- Latency budget: calls take about a second; which interactions can afford that?
- Cost control: per-call vs. cached responses for high-volume text such as room variations
- Context injection: how much world state goes in a prompt, and how is it kept fresh?

---

## Companion Website

A site players can read outside the game.

- [ ] Static site built from `lore/` (player-facing lore) plus a help page exported from the command registry, so it never drifts from the game. No `design/` or `planning/` docs (spoilers).
- [ ] Interactive orbital survey map with toggleable layers over `worldgen/orbital_survey.png` (exact 1:1 to `data/world/map.txt`): add a `--clean` borderless export to `worldgen/render_survey.py` and overlay zone hexes, biomes, coherence heat, landmarks, and discovered trails from `data/zones/*.json` via SVG/Canvas or Leaflet `L.CRS.Simple` (idea, 2026-12-23).

---

## Guiding Principles

- **No magic numbers in zone files** — behavior comes from flags and structured data, not hardcoded logic.
- **Everything is a file** — accounts, characters, zones, world save. No database until there's a clear reason to add one.
- **Reboots are free** — the gateway/game split means code changes never drop players. Lean on it.
- **Test the registry and the world model** — these are the stable cores everything else touches. Keep their test coverage high.
- **Design before code** — write the design doc before the first implementation PR. Put open questions there. Answer them before implementation starts.
