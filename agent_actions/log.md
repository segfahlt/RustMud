# Agent Actions Log

Single append-only log. All timestamps are UTC. Most recent entries at the bottom.

Format per entry:
```
## YYYY-MM-DDTHH:MM:SSZ | Category
**Files:** ...
**Description:** ...
```

Categories: `Code` `Architecture` `Refactor` `Fix` `Config` `Docs` `Design` `Planning`

---

## 2026-06-12T01:00:00Z | Architecture, Code
**Files:** `src/world/`, `src/lib.rs`, `Cargo.toml`
**Description:** Initial world model. `Zone`, `Room`, `RoomRef`, `Direction` structs. Rooms have exits as `HashMap<Direction, RoomRef>`. Zones loaded from `data/zones/*.json`. `schemars` added for JSON Schema generation. `src/bin/schema.rs` prints the zone schema.

## 2026-06-12T02:00:00Z | Architecture, Code
**Files:** `src/commands/mod.rs`, `src/commands/registry.rs`
**Description:** Command registry with `CommandDef` structs and priority-based prefix matching. Lower number = higher priority. Resolution order: exact name → exact alias → prefix match sorted by priority. `AmbiguousCommand` error on same-priority ties. Direction commands at priority 5, regular at 10, admin at 20 — this resolved `s` matching both `south` and `shutdown`.

## 2026-06-12T03:00:00Z | Architecture, Code
**Files:** `src/bin/gateway.rs`, `src/proto.rs`, `src/main.rs`
**Description:** Two-binary architecture. Gateway holds TCP connections on port 4000, communicates with game over Unix socket `/tmp/rustmud.sock` via newline-delimited JSON. Game loop is freely restartable — gateway re-announces all clients on reconnect. `ClientInfo` stores `character_id` per socket for seamless reboot restore.

## 2026-06-12T04:00:00Z | Code
**Files:** `src/persist.rs`, `src/main.rs`
**Description:** State save/restore. `WorldSave` persisted to `data/save/state.json` on every clean shutdown or reboot. Stores `CharacterSave` (zone_id, room_id, health, max_health) keyed by character_id. Loaded on game startup to restore player positions without re-prompting.

## 2026-06-12T05:00:00Z | Code
**Files:** `src/persist.rs`, `src/main.rs`
**Description:** Account system with argon2id password hashing. One account, multiple characters. `CharacterFile` with stable id = `name.to_lowercase()`. Character select screen on login. Session state machine: NeedUsername → NeedPassword/NeedNewPassword → CharacterSelect → NeedCharName → Playing. Seamless reboot reconnect via gateway-stored `character_id`.

## 2026-06-12T06:00:00Z | Architecture, Code
**Files:** `src/persist.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/main.rs`, `src/bin/gateway.rs`
**Description:** Non-exclusive `Permission` enum on `CharacterFile`: player, remort, builder, monitor, dev, admin. `has_perm()` where Admin satisfies any check. `SessionState::Playing` caches permissions loaded at login. Admin commands: `shutdown`, `reboot`, `reboot refresh`. `Signal` enum + `mpsc::channel` for admin→main loop coordination. `GatewayMsg::DisconnectAll` and `GatewayMsg::Shutdown` added to IPC.

## 2026-06-12T18:00:00Z | Architecture, Refactor
**Files:** `src/persist.rs`, `src/main.rs`
**Description:** Moved `permissions` from `AccountFile` to `CharacterFile`. Rationale: one account can hold an admin character and a regular player for testing — permissions should be per-character. `restore_character()` now reads permissions from char file. `#[serde(default = "default_permissions")]` added to `CharacterFile.permissions` for backward compat with existing files.

## 2026-06-12T18:15:00Z | Code
**Files:** `src/main.rs`
**Description:** Bootstrap admin. First character ever created (detected by `data/characters/` being empty at creation time) receives `[player, admin]` permissions automatically. Subsequent characters get `[player]`. Welcome message notes the grant. Eliminates the need to manually edit JSON to get initial Admin access.

## 2026-06-12T18:30:00Z | Docs
**Files:** `README.md`
**Description:** Project README covering architecture overview, features list, build/run instructions, data layout table, permissions table, admin commands table, and test instructions.

## 2026-06-12T18:35:00Z | Config
**Files:** `.gitignore`
**Description:** Added `data/accounts/`, `data/characters/`, `data/save/` to gitignore. Runtime state, not source. Zone files in `data/zones/` remain tracked.

## 2026-06-12T19:00:00Z | Docs, Planning, Design
**Files:** `docs/architecture.md`, `docs/adding-commands.md`, `planning/roadmap.md`, `design/economy.md`, `design/llm-integration.md`, `agent_actions/log.md`
**Description:** Full agentic helper file structure. Architecture doc covers IPC protocol, session state machine, persistence, module layout, reboot mechanics, and extension points. Adding-commands guide covers all three layers (Command variant, CommandDef, execute handler). Roadmap captures 7-phase vision through LLM integration. Economy design covers currency, shops, player vendor stands, auctions. LLM integration design covers 5 use cases, model selection, technical architecture, and open questions. Agent actions log consolidated from dated files into single append-only log with UTC timestamps.

## 2026-06-12T19:30:00Z | Design, Planning
**Files:** `design/objects.md`, `design/fixtures.md`, `design/socials.md`, `design/olc.md`, `design/world-map.md`, `design/player-stats.md`, `design/races.md`, `design/classes.md`, `design/crafting.md`, `design/environment-manipulation.md`, `planning/theme-lore.md`
**Description:** Placeholder design files created for all major upcoming systems: objects/items, fixtures, socials, OLC, world map, player stats/attributes, races, classes, crafting, and environment manipulation (spells/psionics). Theme and lore discussion document created in planning/ to anchor all content decisions before implementation begins.

## 2026-06-12T20:30:00Z | Planning
**Files:** `planning/theme-lore.md`
**Description:** World bible established for The Eye. Core decisions locked: MUD name is The Eye (also the black hole's settler name). Setting is a sci-fi frontier colony on a hostile alien world orbiting a stellar-mass black hole. The Coherence is the quantum biotic network connecting all planetary life, amplified by the black hole's gravitational gradient. The Shaper is the singular (intentionally ambiguous) extra-dimensional intelligence that cultivated the Coherence over geological timescales — its singularity seeds religion, factions, and castes. Humans are not enemies of the planet but irritants at the wrong quantum frequency; symbiont bonding shifts a character's signature toward compatibility over time. Five factions established: Corporate, Settlers, The Adapted (passive generational change), The Synchronized (deliberate bonding), The Orthodox, The Seekers. Caste structure documented. World events system (Coherence threat level + quantum ship arrivals) and dual power systems (tech vs. symbiont bonding) documented. Open questions listed for next session.

## 2026-06-12T21:30:00Z | Planning, Design
**Files:** `planning/theme-lore.md`, `design/character-creation.md`, `design/firstfall.md`
**Description:** World bible updated with arrival narrative, faction details, and naming. The first colony ship named The Perihelion (settler idiom: "pulling a perihelion" = getting lucky when you had no right to). Landing base: Corporate name Port Meridian, settler name Firstfall. Newbie zone: The Receiving. Character creation design doc created: 3-step flow (name, profession, personal items), 8 professions with starting skills and locker contents, personal items list of ~25 Earth goods across weapons/tools/medical/tech/provisions/sentimental categories. Firstfall zone design created: 12 facility areas (cryo-bay, The Receiving, Corporate Admin, Medical, Engineering Bay, Supply Depot, Canteen, Barracks, Settler Quarter, Research Station, Orthodox Gathering, Perimeter/Gates), each with key rooms and NPCs. Zone progression table from Firstfall outward documented.

## 2026-06-12T22:15:00Z | Planning, Design
**Files:** `planning/theme-lore.md`, `design/firstfall.md`
**Description:** Firstfall geography and age locked in. Colony is 1 year old, ~700 residents. Firstfall sits on a coastal bluff overlooking Perihelion Bay — a natural deepwater harbor formed from the flooded southern rim of an ancient impact crater (~50,000 years ago). Corporate chose the site for mineral-rich ejecta deposits (surface mining base for year one) plus the sheltered port. Serious deposits at the impact center, several miles north, are future content. The impact zone center is Coherence-dead — ecosystem that regrew is younger and strange. Gates updated to cardinal N/E/W/S: South (shuttle pad + harbor, primary entry), North (debris field, resource runs, most-used), East (coastal scrubland, lower Coherence), West (restricted, continental interior). Developed area extends ~1 mile north and east. Zone progression table updated. Mira corrected — not Groundborn, arrived as a child on The Perihelion. Bay ecosystem noted as open question.

## 2026-06-13T00:00:00Z | Planning, Design
**Files:** `planning/theme-lore.md`, `design/firstfall.md`
**Description:** Population revised down to ~100. Original landing was far larger — the planet killed the rest through ecosystem aggression, alien pathogens, equipment failure, and disappearances. The survivors are the careful, the lucky, and the ones who started listening. Empty bunks and unused prefabs tell the story.

## 2026-06-13T01:00:00Z | Design, Zone Data
**Files:** `data/zones/002_forest.json`, `data/zones/001_town.json`
**Description:** Built out Zone 2 (Firstfall) — 37 rooms across all 12 facility areas: The Receiving (6-room intake sequence), Main Street (3 rooms + North Gate), Supply Depot, Corporate Administration (5 rooms), The Canteen, Engineering Bay (4 rooms), Medical Facility (3 rooms + East Gate), Barracks, Settler Quarter (4 rooms), Orthodox Gathering (2 rooms), Research Station (2 rooms), Wall Walk NW. Zone 1 (Arrival) connections verified and intact. All exits validated.

## 2026-06-13T01:30:00Z | Zone Data, Config
**Files:** `data/zones/003_debris.json`, `data/zones/004_coast.json`, `data/zones/005_interior.json`
**Description:** Stub zones for all three outer-gate exits — Debris Field (North Gate), Coastal Scrubland (East Gate), Continental Interior (West Gate). Each has one room with a return exit to the appropriate Firstfall gate. Required for world validation. Zone 5 stub added after initial omission caused test failure.

## 2026-06-13T02:00:00Z | Design
**Files:** `design/world-building.md`
**Description:** Room writing style guide created. Covers the core rule (each room independently intelligible, no adjacent-room context assumed), exit description rules (sensory cues not room names), room anatomy, sensory priority, Corporate vs settler aesthetic, The Coherence (never named, only observed), The Eye (always visible outdoors, never dramatized after first view), environmental accumulation, and ML/LLM integration instructions. Intended to serve as a system prompt context document for agentic world evolution.

## 2026-06-13T02:15:00Z | Zone Data
**Files:** `data/zones/001_town.json`, `data/zones/002_forest.json`
**Description:** Full audit and rewrite of all room descriptions in both zone files per world-building.md core rule. Primary violation pattern: closing sentences that named adjacent rooms ("The cryo-bay is to the east", "Admin lobby is south", "The supply depot entrance is east"). Fixed across all 44 rooms — replaced named-room directional hints with sensory/physical descriptions, or removed them where exits are self-evident. Loader test updated: "Town Square"/"Dark Clearing" → "Cryo-Bay (zone 1, room 1)"/"Intake Lobby (zone 2, room 2)". All 84 tests pass.

## 2026-06-13T03:30:00Z | Design
**Files:** `design/fixtures.md`, `design/world-building.md`
**Description:** Fixture display model finalized. Two-layer approach: (1) state_lines — a map of state keys to one-liner strings, rendered at room enter/look time, no events needed; (2) transition broadcasts — when a handler changes fixture state it broadcasts a message to the room, then state_line picks up automatically for all subsequent enters. Coherence fixtures use global threat level as the state key instead of stored state (coherence_driven: true). Room output order documented: name → description → fixture state lines → object look lines → exits. Rust implementation shape added to fixtures.md. world-building.md updated with room output order section.

## 2026-06-13T03:00:00Z | Design
**Files:** `design/objects.md`, `design/fixtures.md`
**Description:** Full design of both the object system and fixture system. Objects: template/instance model, categories (weapon/armor/tool/consumable/component/container/data/trade/bonded), flags (EARTH_ORIGIN/NO_DROP/BONDED/STACKABLE/etc.), weight category system (tiny/light/medium/heavy/bulky), equipment slots, condition/durability (pristine→broken), special types (Earth items, corporate gear, settler-made, symbiont-bonded), persistence model, template storage layout, cargo locker integration with character creation. Fixtures: 7 categories (structural/container/crafting_station/environmental/toggle/commerce/coherence), full JSON schema with examples for each type, verb dispatch model, requirements system (skill/item/permission/faction/bonding_level), crafting station integration with separate recipe registry, state persistence via FixtureRef, zone file integration, Firstfall fixture inventory (23 fixtures planned across 16 rooms), LLM integration guidance, OLC implications. This makes every NPC significant and the colony's desperation for new arrivals narratively earned.

## 2026-06-13T05:00:00Z | Code, Zone Data
**Files:** `src/world/object.rs` (new), `src/world/fixture.rs` (new), `src/world/room.rs`, `src/world/zone.rs`, `src/world/mod.rs`, `src/world/loader.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/main.rs`, `data/zones/001_town.json`, `data/zones/002_forest.json`, `Cargo.toml`
**Description:** Full implementation of the object and fixture systems. New types: ObjectTemplate, ObjectInstance, ObjectCategory, ObjectFlag, Weight, Condition, ObjectRegistry (HashMap<String, ObjectTemplate>), Fixture, FixtureState, FixtureCategory. Room now holds fixtures: Vec<Fixture> and objects: Vec<ObjectInstance>; render() takes &ObjectRegistry and outputs fixture state lines + room-look lines between description and exits. World gains object_registry field built during load. Loader extended: ZoneFile.object_templates registers templates globally; RoomFile.objects are ObjectSpawnFile references that become instances at load time. New commands: Examine (look at <thing> routes here too), Get, Drop, Inventory — all wired through registry with correct priority (movement beats item commands on single chars). Player gains inventory: Vec<ObjectInstance>. CharacterSave gains inventory with #[serde(default)]. do_save and restore_character handle inventory persistence. Zone 1 adds perihelion_manifest template and spawns one in Cargo Bay 3. Zone 2 adds 4 Earth-origin templates (handwritten_note, personal_photograph, old_paperback, earth_whiskey) and 7 fixtures across 6 rooms: orientation_screen (Briefing Room), landing_roster (Records Room), coffee_urn + canteen_notice_board (Canteen), forge (Forge), wall_garden + devotional_focus (coherence-driven, Wall Garden and Orthodox Hall). uuid = "1" added to Cargo.toml. All 106 tests pass.

## 2026-12-08T15:31:41Z | Code, Architecture, Zone Data, Docs
**Files:** `src/npcs.rs` (new), `src/world/npc_template.rs` (new), `data/npcs/` (new), `data/objects/` (new), `src/mob/player.rs`, `src/world/object.rs`, `src/world/loader.rs`, `src/game.rs`, `src/main.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/events.rs`, `src/creation.rs`, `src/mob/monster.rs`, `src/world/mob_template.rs`, `data/buildings/*.json`, `design/npcs.md`, `design/events.md`, `design/character-creation.md`, `planning/roadmap.md`, `AGENTS.md`
**Description:** Core NPCs: hand-written NPCs load from `data/npcs/*.json` and stand in their home rooms (Priya, Maren, Fatima, Westing). `talk [to] <npc> [text]` and `ask <npc> [about] <topic>` raise `Talk` events answered by a listener attached to the NPC; replies match topic keys as whole words, every greeting ends with the NPC's `hint`, `ask <npc> self` gives their `story`, and speech is green. Per-player NPC history is saved. A name typed in full beats a longer run that only starts a name ("ask corporal west"); talking to a player points to say/whisper. Equipment: 12 slots (neck, two rings, torso replacing body with a serde alias, legs, waist, back added); `wear` renamed `equip` (alias kept) and it wields weapons; NPCs and creatures are dressed from an `equipment` list (`Gear`, plain ids or containers with contents) the same way a player's `equip` places items; worn containers work with open/get/put; `examine` lists Wearing/Holding. Shared object templates load from `data/objects/` before zones (49 starter items, Earth and local). Names are ASCII-only. `ofind` searches lockers, containers at any depth and NPC gear. `eventlog` names the NPC spoken to. Every command has a detailed help page (`details` field) with cyan Usage/Aliases/Examples/See also labels; a test keeps every help line within 80 columns. 731 + 11 + 23 tests pass.

## 2026-12-08T15:58:47Z | Refactor, Docs
**Files:** `src/game.rs` → `src/game/` (`mod.rs`, `look.rs`, `movement.rs`, `items.rs`, `containers.rs`, `equipment.rs`, `comms.rs`, `ohelp.rs`, `admin.rs`, `test_support.rs`), `src/main.rs` → `src/bin/rustmud/` (`main.rs`, `startup.rs`, `server.rs`, `session.rs`, `login.rs`, `auth.rs`, `characters.rs`, `playing.rs`, `restore.rs`, `saves.rs`, `wire.rs`, `ai_runner.rs`, `test_support.rs`), `src/persist.rs`, `AGENTS.md`, `CLAUDE.md`, `README.md`, `docs/architecture.md`, `docs/adding-commands.md`, `memory/design_comms.md`
**Description:** Split the two monoliths by topic with no behaviour change. `game.rs` (5,100 lines) became `src/game/`, one file per topic, each holding its own tests; shared test fixtures are in `game/test_support.rs`. The game server moved to `src/bin/rustmud/` (binary name and `target/debug/rustmud` unchanged); `main.rs` only calls `load_game()` (`startup.rs`) then `run()` (`server.rs`), and the login, character menu, auth pool, play input, restore, saves and wire code each have a file. The builder/admin reports (`ofind`, `mobgen`, `areainfo`, `eventlog`) moved from the server into the library as `game/admin.rs`, since they need only `GameState`; `PLAYERS_DIR` moved to `persist.rs` for them. Code was moved by item with scripts and checked line by line against the originals; only imports, module wiring, `pub(super)` where another file needs an item, file headers and the `main()` seam differ. Docs point at the new layout. 735 + 11 + 19 tests pass, the same tests as before.

## 2026-12-08T16:40:27Z | Docs
**Files:** `AGENTS.md`, `README.md`
**Description:** Brought both up to date with the code (drafted by a docs-housekeeping agent, checked against the source and corrected): AGENTS.md gains a Core Subsystems overview and lists every module (login_guard, creation, appearance, describe, ai, events, npcs, clock, gmcp, pager, prefs, names, world/npc_template, world/evolution), the objects/npcs/world/wiped data folders, and the current GameMsg/GatewayMsg message types. README gains a live-systems summary, the PERSONAL and CLOSEABLE flags, the 12 equip slots, open/close, the equip/remove aliases, the communication and NPC commands, directions, time/describe/pref/quit, and the mobgen/areainfo/eventlog admin commands. Corrections to the draft: rings use `ring` (no `ring_left` name exists), `data/wiped/` holds hand-made wipe archives (the game's delete removes a character's files for good; `.orphaned` copies appear in `data/state/players/` only when a new character takes a deleted one's id), and talk/ask show their optional words and `ask <npc> self`.

## 2026-12-08T16:45:00Z | Docs, Design, Planning
**Files:** `Running.md`, `docs/architecture.md`, `docs/adding-commands.md`, `planning/roadmap.md`, `planning/theme-lore.md`, `design/game-clock.md`, `design/gmcp.md`, `design/character-creation.md`, `design/firstfall.md`, `design/socials.md`, `design/olc.md`, `design/world-map.md`, `design/llm-integration.md`, `design/objects.md`, `design/fixtures.md`, `design/world-structure.md`, `memory/MEMORY.md`, `memory/design_comms.md`, `memory/design_npc_ai.md`, `memory/design_economy.md`, `memory/design_power.md`, `memory/lore_world.md`, `memory/lore_biology.md`, `lore/biology-genetics.md`, `lore/biology-fauna.md`, `lore/biology-flora.md`, `agent_actions/2026-06-12.md` (deleted)
**Description:** Full documentation freshness pass across the repo. Updated `docs/architecture.md` (IPC GMCP/NAWS messages, `Creating`/`Delete*` session states, newer persistence fields, static data paths, and full module list), `docs/adding-commands.md` (`details` field, priority tiers 30/99, `describe` case preservation), and `Running.md` (`mkdir -p schema`). Synced `planning/roadmap.md` with already-built features and updated `planning/theme-lore.md` (`Kepler-442b` and regional Coherence decision). Synced `design/` specs (`game-clock`, `gmcp`, `character-creation`, `firstfall`, `socials`, `olc`, `world-map`, `llm-integration`, `objects`, `fixtures`, `world-structure`) with current implementation status, unified object/fixture model, 12 equip slots, and 8 horizontal outdoor directions. Updated `memory/` (`MEMORY.md` authority note, `design_comms.md` built items, `design_npc_ai.md` superseded banner, fixed 10 broken `[[...]]` links), fixed `"unnattuned"` typos in `lore/` and `memory/`, and removed superseded `agent_actions/2026-06-12.md`.

## 2026-12-08T23:23:25Z | Design, Planning
**Files:** `design/player-stats.md`, `design/skills.md` (new), `planning/roadmap.md`
**Description:** Draft designs for review. Player stats: the six D&D stats (3–20, modifier (stat−10)/2) set by 27-point buy plus a +2/+1 profession bonus, rising slowly from skill use up to 20 each and 90 in total, with raise/lower/lock; HP, stamina and (once attuned) Focus from CON, WIS and the Conditioning skill; Eye stats Attunement, Exposure, Friction, Composure and hidden Scrutiny, from `lore/coherence-field.md` and `planning/theme-lore.md`; a `score` layout. Skills: 58 skills grouped by the era in which they usually become useful (survival 27, building 16, industry and power 15), all open from the start with no world locks or prerequisites; learned by practice, study (`kb`, manuals), salvage and tinkering, and teaching, with study capped at 30 and teaching at 30 below the teacher's value (a 20-minute session gives at most 1.0 point, one session per student per skill per real day); related skills speed gains; bootstrap stations so a lone player can practise; 0–100 with named ranks, gains only from challenging use with a per-skill cooldown, a 700-point cap managed by raise/lower/lock, crafting as skills, each profession's four creation skills mapped to the list. A "What trains each skill" section: skill checks through one shared `skills::attempt`, exertion through a skills listener on the event core (moving outdoors reads the traffic stage, zone coherence, biome and load, so breaking trail trains more than walking roads), and a table for all 58 skills of what trains each and whether it could be wired today (Conditioning, Navigation, Medicine, Xenobiology). User decisions: no character levels (the roadmap's "experience points, levels" item is replaced), no world locks, and the world must stay playable with few players.

## 2026-12-09T00:02:04Z | Design, Planning
**Files:** `design/death.md` (new), `design/player-stats.md`, `planning/roadmap.md`
**Description:** Draft death design from the user's idea: colonists register with a cloning station at creation; on death the station pulls their pattern from the coherence into a new clone, and deeply attuned players can bring the dead back on the spot. Decided by the user: death lowers stats for a while and lowers Composure (Composure kept). Proposed: corpse and gear stay where the player fell, the pattern lingers 5 minutes, clone sickness of −2 to all stats wearing off over an hour (stacking to −6), −25 Composure, an Exposure spike and a small Attunement gain; costs and risks for on-the-spot resurrection; open questions. The roadmap's death item now points to the design.

## 2026-12-09T00:39:11Z | Review, Design
**Files:** `design/player-stats.md`, `design/skills.md`, `design/death.md`, `planning/roadmap.md`, `memory/design_progression.md`
**Description:** Fixes from the code review of the stats, skills and death drafts. Existing characters' health is scaled to the new HP maximum instead of exceeding it; teaching no longer trains Leadership (the doc said both); skills needing Attunement cannot be practised, studied or taught before that stage; death gives Attunement only in dense coherence and once a real day, so dying on purpose cannot farm it; starting values for each profession listed explicitly; `data/world/creation.json` named as needing the new skill wording; for a skill with two stats, growth picks one at random; the roadmap's duplicate starting-skills item removed and `stats` dropped as a display command; `memory/design_progression.md` no longer describes an XP pool or quest-locked skills.

## 2026-12-09T00:41:32Z | Housekeeping
**Files:** `.gitignore`, `data/state/last_room_id` (untracked), `src/world/loader.rs`, `design/olc.md`
**Description:** At the user's request, `data/state/last_room_id` (the runtime room id counter) is ignored by git and no longer tracked; each machine keeps its own copy, and a fresh clone starts the counter from the highest room id in `data/buildings/` as before. The comment in `flush_room_id_sequence` no longer says the file is tracked. `design/olc.md` notes that ids must stay unique across machines once rooms built in the game are saved into shared data.

## 2026-12-09T00:57:48Z | Code
**Files:** `src/stats.rs` (new), `src/game/stats.rs` (new), `data/world/stats.json` (new), `src/creation.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/game/containers.rs`, `src/gmcp.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/lib.rs`, `src/bin/rustmud/{main,startup,restore,characters}.rs`, `AGENTS.md`, `README.md`, `docs/architecture.md`, `docs/adding-commands.md`, `design/player-stats.md`, `design/character-creation.md`, `design/gmcp.md`
**Description:** Player stats, build step 1 of `design/player-stats.md`. Six stats (STR, DEX, CON, INT, WIS, CHA) set by a 27-point point-buy step in creation after the profession, with the profession's +2/+1 bonus and a `suggested` spread per profession. HP (20 + 4×CON) and stamina (50 + 3×CON) from CON. Attunement, Exposure, Friction, Composure and Scrutiny are stored at their starting values with no effects yet. Characters saved before stats get 10 in each plus the bonus, health scaled to the new maximum, and a one-time `pointbuy`. New commands: `score`, `stat <name> raise|lower|lock`, `pointbuy`. GMCP `Char.Vitals` gains stamina as `ep`/`maxep`; `Char.Status` gains the six stats. All numbers in `data/world/stats.json`, validated against `creation.json` at startup. Tested by unit and behaviour tests and live on the running game (new character, `score`, `stat`, and `pointbuy` on a test character with its stats stripped).

## 2026-12-09T01:01:55Z | Review
**Files:** `src/stats.rs`, `src/game/stats.rs`, `src/commands/registry.rs`, `src/commands/mod.rs`
**Description:** Fixes from the code review of the stats feature. `rescale` no longer panics when a maximum is 0, and `stats.json` validation now rejects zero vitals, cost entries outside the buyable range, a `legacy_value` outside it, and a `total_max` below the highest total a character can start with (computed from the costs and budget). Bonuses add with saturation. The point-buy sheet's error for unknown input no longer names words that only work during creation. `pointbuy` with more than one change is refused with its usage (gives the command an error-case parse test). `SheetResult` derives Debug.

## 2026-12-09T01:33:00Z | Code
**Files:** `src/skills.rs` (new), `src/game/skills.rs` (new), `data/world/skills.json` (new), `data/world/creation.json`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/gmcp.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/lib.rs`, `src/bin/rustmud/{main,startup,restore}.rs`, `AGENTS.md`, `README.md`, `docs/architecture.md`, `docs/adding-commands.md`, `design/skills.md`, `design/gmcp.md`, `design/character-creation.md`, `planning/roadmap.md`
**Description:** Skills, build step 1 of `design/skills.md`. The 58 skills generated from the design's tables into `data/world/skills.json`, with eleven groups (proposed here and added to the design), ranks, eras, the 700 cap and each profession's starting skills; validated against `creation.json` and the Attunement stages at startup. Values are kept in tenths so 0.1 gains add exactly, and saved with one decimal. New and older characters get their profession's starting skills (older ones are told once). New commands `skills [all|<group>|<era>]` and `skill <name> raise|lower|lock`; GMCP `Char.Skills.Get` answers with groups, a group's list or one skill's info, as IRE does. `creation.json`'s per-profession skill text now shows the real starting skills, with a test keeping it in step. Also marks the stats and `score` roadmap items. Tested by unit, parse and behaviour tests and live on the running game.

## 2026-12-09T01:36:36Z | Review
**Files:** `src/skills.rs`, `src/game/skills.rs`
**Description:** Fixes from the code review of the skills slice. A skill locked or lowered before it is trained now shows in the plain `skills` list. Saved skills no longer in `skills.json` are dropped at login (and logged) so the total matches the list. Typed names are escaped in error messages. Groups and eras both match by the start of their name (two letters at least), with a "Which:" reply when several match, and an empty group gets its own message. Validation rejects duplicate skill names and skill names that clash with a group, an era or `all`. `CharacterSkills` keeps its map private behind methods, as AGENTS.md asks.

## 2026-12-09T12:34:08Z | Data
**Files:** `data/accounts/billy.json`, `data/characters/billy.json` (removed), `data/state/players/billy.json` and `.bak` (removed); none tracked by git
**Description:** At the user's request, deleted the character Billy so they can start a new one on the `billy` account. Done as the game's own delete does (`persist::delete_character`): removed from the account, character file and player save and backup removed. No item anywhere was bound to Billy, so there was nothing to purge. The game server was stopped during the delete and restarted after.

## 2026-12-09T12:41:07Z | Planning
**Files:** `planning/roadmap.md`
**Description:** The user kept character names to 3–24 letters A–Z after reviewing why (lookalike letters, the name is the file name, `tell`/`whisper` take one-word names, no colour codes). Added their idea of a display name for flair to the roadmap, with the constraints it must keep. Corrected the `group` item, which still promised shared XP, against the no-levels decision.

## 2026-12-09T12:46:38Z | Design
**Files:** `design/player-stats.md`
**Description:** User decision: stat growth from skill use gets harder as a stat rises (10 to 11 far easier than 17 to 18). Replaced the flat 2% per skill gain with a proposed `6% × ((20 − stat) ÷ 10)²`, with a table of chances and average gains needed (checked by script); the 6% and the exponent are to be settings in `stats.json`. The user also accepted the point-buy limits (buy to 15, 17 at creation, 20 per stat, 90 total) for now, to be tuned over time.

## 2026-12-09T13:50:42Z | Code
**Files:** `src/creation.rs`, `src/ai.rs`, `src/describe.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/game/mod.rs`, `src/bin/rustmud/characters.rs`, `design/character-creation.md`, `design/ai.md`
**Description:** At the user's request, creation gains a step after the personal items: "What do others notice about you?" Up to 300 characters of facts (as for `describe <facts>`), `skip` or `back`; free text, so `cancel` is an answer there. The summary shows them, escaped. The first AI description is written from the facts as well as the appearance, profession and belongings; the facts are tagged as player material and win where they differ from the appearance. Found live: a player who left before the reply arrived lost the facts, since the login retry had none. The facts are now kept on the player and in the save (`description_facts`) until a first description lands. The word-list fallback does not use them. Verified live: created a character with facts, left within a second, logged back in; the description used them and the saved facts were cleared. Also corrected the creation design, which still said starting skills are not granted. Test character Factcheck on the statstest account was created for this.

## 2026-12-09T13:55:44Z | Fix
**Files:** `src/describe.rs`, `src/ai.rs`, `src/creation.rs`, `src/bin/rustmud/characters.rs`, `src/bin/rustmud/session.rs`, `docs/architecture.md`, `design/ai.md`, `design/character-creation.md`, `agent_actions/log.md`
**Description:** Fixes from the code review of the facts step. A failed first description (daily cap, provider error, a reply that breaks the rules) no longer throws the creation facts away: a word-list description stands in, the facts stay saved, and each login asks again until a description written from them arrives; accepting one with `describe` ends the wait. Without AI set up, a player who gave facts is told they are kept for later. The first-description prompt now says which pronouns win when facts and appearance differ. The cancel hint, the creation design and a code comment now say that `cancel`/`quit` count as text at the free-text steps. The player-file row in the architecture doc lists the new and recent fields. Today's three log entries used the category "Feature", which the log does not allow; they now say "Code". Verified live with a second test character; both test characters (Factcheck, Facttwo) were deleted afterwards. Left as is: a description that arrives after the player left is dropped and asked for again at the next login (older behaviour).

## 2026-12-09T14:13:50Z | Code
**Files:** `src/creation.rs`, `src/ai.rs`, `src/describe.rs`, `src/bin/rustmud/characters.rs`, `src/bin/rustmud/server.rs`, `design/ai.md`, `design/character-creation.md`
**Description:** At the user's request: (1) "habits" removed from the describe instructions players see (the `describe` help, the creation facts prompt, the no-facts message, the example, which is now "crooked nose"); the design's sample output, which also broke the no-history rule, corrected. The AI prompt's own rule allowing a habit the player names is unchanged. (2) The description is now written during creation: a Description step after the facts shows the AI's version with `accept`, `retry`, `back` (change the facts, a new version follows) and `skip`; the summary shows it and has `back`. Replies are routed to the creation session by connection (`Purpose::CreationDescription { request }`); numbered requests drop stale replies. Creation requests count against the account's hourly limit of five (testing mode lifts it). Without AI the step is skipped. An accepted description is the character's description on arrival, with no further AI call. Verified live: write, retry, back to new facts, accept, back from the summary, create; and skip. Test characters Descone and Desctwo created and deleted.

## 2026-12-09T14:20:33Z | Fix
**Files:** `src/creation.rs`, `src/describe.rs`, `src/bin/rustmud/characters.rs`
**Description:** Fixes from the code review of creation-time descriptions. New facts drop the description written from the old ones, so a failed new version can't let the old text be accepted. A reply is checked against the account and draft name as well as the connection and request number, since connection numbers restart with the gateway. An old failure note is cleared on accept or skip. The summary's `back` hint says where it goes (description or facts). The writing screen says `back` works while waiting. A rename after a taken name drops the description written for the old name. Idle account keys leave the rate-limit map. `Draft`'s request state is private behind methods. The server-side steps (sending a request, routing its reply, arriving with the description) are plain functions with tests.

## 2026-12-09T14:20:33Z | Code
**Files:** `src/creation.rs`, `src/bin/rustmud/characters.rs`
**Description:** At the user's request, creation steps no longer run together: every creation screen starts with a blank line and a full-width cyan rule naming the step (Appearance, Profession, Stats, Personal items, What others notice, Description, Summary), and a note from the previous step is followed by one blank line, not two. The facts and description headers now match the others' colours. Tested, and checked live on the items-to-facts transition the user pasted.

## 2026-12-09T14:24:56Z | Fix
**Files:** `src/creation.rs`, `src/ai.rs`, `src/bin/rustmud/characters.rs`, `src/bin/rustmud/server.rs`, `design/ai.md`, `design/character-creation.md`
**Description:** Fixes from the second code review. Request numbers were per draft and restarted at 1, so after `cancel` and a new draft with the same name a late reply from the abandoned one could be shown and accepted; each draft now takes its own block of ids from a process-wide counter (`u64`), so ids never repeat while the server runs. `skip` now works while a description is being written, and the writing screen says so. The reply routing is a tested function (`creation_request`). The designs now say where the summary's `back` goes without AI, that `cancel` cancels at the description step, and that admin status does not lift the creation limit (it isn't known until a character is chosen). Checked live: skip during writing.

## 2026-12-09T15:10:50Z | Code
**Files:** `src/creation.rs`
**Description:** At the user's request, more space between creation steps, in the layout they sketched: two blank lines, then three cyan rules (full, titled with the step name, full), then a blank line before the step's text. Tested and checked live.

## 2026-12-09T15:21:46Z | Code
**Files:** `src/help.rs` (new), `data/world/help.json` (new), `src/game/mod.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/lib.rs`, `src/bin/rustmud/main.rs`, `src/bin/rustmud/startup.rs`, `AGENTS.md`, `README.md`, `docs/architecture.md`
**Description:** At the user's request, help topics for everything on the score screen: Stats (stat total, directions), the six stats, Modifier, Hit points, Stamina, Attunement, Exposure, Friction and Composure. Topics live in `data/world/help.json`; numbers are `{placeholders}` filled from `stats.json`/`skills.json` and each stat topic lists the skills it governs from `skills.json`, so the help can't drift from the game. Each topic says what is not in the game yet (checked in code: only CON's effect on HP and stamina, and healing by medical items, exist today). `help <word>`: a topic's name or keyword first, then commands, then topics by the start of their name; `help` lists the topics. Startup validation refuses keywords that would hide a command's help, duplicate keywords, unknown stats, placeholders and see-also targets. `score` and `stat` help point at the topics. Checked live.

## 2026-12-09T15:30:49Z | Fix
**Files:** `src/help.rs`, `src/creation.rs`, `src/game/mod.rs`, `src/bin/schema.rs`, `src/bin/rustmud/main.rs`, `src/bin/rustmud/startup.rs`, `AGENTS.md`
**Description:** Fixes from the code review of help topics and creation descriptions. Startup now refuses a topic word that is the start of any command name, not just an exact name (none of the shipped words is). Attunement stages are shown as thresholds ("early from 10"), since Attunement is fractional and integer ranges disagreed with `score` at values such as 9.6. The AI description is word-wrapped with an indent on the description screen and the summary; the width test now uses a 400+ character description. A rename after a taken name keeps the accepted description unless it mentions the old name. A test runs topic help through `execute()`. `help.json` has a JSON Schema (`cargo run --bin schema help`), per AGENTS.md. Alignment fixed in `main.rs` and `startup.rs`; comments that only repeated a function's name removed. Checked live.

## 2026-12-09T15:35:06Z | Code
**Files:** `src/ai.rs`, `design/ai.md`
**Description:** User decision: habits are never written into descriptions, even when a player's facts name one. Removed the prompt's exception that wrote a named habit as a tendency; habits join a past, a job and a personality in the facts the model leaves out, and a habit alone no longer counts as something describable. Design updated; a test pins the rule. Checked live: "tall, scar on the chin, always chewing gum" gave a description without the gum. Noted: given only a habit, the model wrote from the recorded appearance instead of answering that nothing is describable; that prompt rule was already not always followed for facts such as "ex-navy" alone.

## 2026-12-09T15:37:15Z | Fix
**Files:** `src/ai.rs`, `src/creation.rs`, `src/describe.rs`, `design/ai.md`
**Description:** Fixes from the code review of the habit change. Facts with nothing visible now get the "nothing to describe" answer even when an appearance is on record (the appearance is only background); before, a habit alone got a description from the appearance. A mark a habit leaves on the body stays (bitten nails, stained fingers); only the habit itself is dropped. The rule is reworded so it no longer mentions player facts in prompts that have none. The creation facts prompt and the `describe` help now tell players habits and manner are left out. The wording-only test was folded into the existing rules test. Checked live: "always chewing gum" alone gives the nothing-to-describe message; "tall, bites her nails" keeps the bitten nails; "tall, scar on the chin, always chewing gum" drops only the gum.

## 2026-12-09T16:40:25Z | Code
**Files:** `src/game/training.rs` (new), `src/skills.rs`, `src/stats.rs`, `src/events.rs`, `src/game/mod.rs`, `src/game/items.rs`, `src/game/look.rs`, `src/game/stats.rs`, `src/mob/player.rs`, `src/world/object.rs`, `src/gmcp.rs`, `src/help.rs`, `src/bin/rustmud/startup.rs`, `src/bin/rustmud/restore.rs`, `data/world/skills.json`, `data/world/stats.json`, `data/world/help.json`, `data/buildings/firstfall.json`, `data/buildings/shuttle_perihelion.json`, `design/skills.md`, `design/player-stats.md`, `design/events.md`, `docs/architecture.md`, `AGENTS.md`
**Description:** Skill gains, build step 2 of design/skills.md. One shared check (`attempt`: 50 + skill − difficulty + 5 × modifier, 5 to 95%) and practice (`practise`: challenge rule, falling chance, related skills, 30 s cooldown per skill kept across logins, cap with lowering skills). Each gain is shown and may raise a governing stat on the 2026-12-09 curve, within the stat and total caps (a lowering stat gives way down to 8). Conditioning adds 0.5 HP and stamina per point. An `Exercise` event listener trains Conditioning and Navigation when a player arrives in an outdoor area on foot (from another area or out of a building, since the shipped world has no area-to-area exits), against the area's traffic stage and, for Navigation, the zone's coherence. Medical items gain a `treatment` (skill, difficulty): used on a wound, success heals fully and failure half. `examine` of a creature trains Xenobiology by food-chain tier. All numbers in `training` in skills.json and `growth`/`vitals` in stats.json, validated at startup. At login skills now load before stats so the maximums include Conditioning. New help topic Training; stat, modifier, HP and stamina topics updated. Checked live: ten gate trips gave Navigation 0.1 and Conditioning 0.1. No skill lists related skills yet.

## 2026-12-09T16:46:48Z | Fix
**Files:** `src/game/training.rs`, `src/game/mod.rs`, `src/skills.rs`, `src/help.rs`
**Description:** Fixes from the code review of skill gains. A skill that cannot be used untrained (Surgery, Explosives) can no longer be learned from 0 by failing at it. Gains from walking now follow the new place's description: listener gains are held as notes for the acting player and `execute()` appends them, instead of the outbox, which was sent first. Startup also refuses a treatment on an item that is not a healing consumable; `treatment_problems` is tested against the shipped items. The `training` block in skills.json is required (its old default could never pass validation). Cooldowns are dropped at logout once none is running. The help gain chance is rounded. `Debug` on `Rules` and `Exercise`. Checked live: the gain line comes after the area text.

## 2026-12-09T16:55:37Z | Config
**Files:** `data/world/skills.json`, `src/skills.rs`, `design/skills.md`
**Description:** Every one of the 58 skills now lists two or three related skills (user-approved draft), so the related-skills bonus to gain chance takes effect: a quarter more per related skill at 40 or more, so at most 1.75 times with three. Lists run one way. Startup now also refuses a skill naming itself as related; a test checks every shipped skill lists two or three.

## 2026-12-09T18:47:34Z | Code
**Files:** `src/game/study.rs` (new), `src/skills.rs`, `src/world/object.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/game/mod.rs`, `src/game/skills.rs`, `src/game/stats.rs`, `src/game/training.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/help.rs`, `src/bin/rustmud/startup.rs`, `data/objects/study.json` (new), `data/buildings/shuttle_perihelion.json`, `data/buildings/firstfall.json`, `data/world/creation.json`, `data/world/skills.json`, `data/world/help.json`, `design/skills.md`, `docs/architecture.md`, `AGENTS.md`
**Description:** Study, redesigned by the user: instant study paid for with Insight earned over time, so nobody waits alone in a room. One Insight per 4 active minutes (a minute with a command), held up to 100, saved with the character and shown on `score`. `study <archive|chip> <skill> [insight]` spends it at once, up to 30: a data chip teaches its own skills at 1 Insight per 0.1 (needs a datapad or a terminal), the PERI archive at a terminal any skill but body and field skills at 2 per 0.1. Items gain a `study` field (teaches / reader / archive); ten chips and the survival guide teach skills; terminals in the Perihelion corridor and Firstfall's Records Room; a datapad in every new locker. Startup refuses chips teaching unknown or field skills. New help topic Insight; Training updated.

## 2026-12-09T18:52:31Z | Fix
**Files:** `src/game/study.rs`, `src/game/training.rs`, `src/game/mod.rs`, `src/commands/registry.rs`, `src/commands/mod.rs`, `src/skills.rs`, `data/world/help.json`
**Description:** Fixes from the code review of study. A relog in the same minute no longer counts that minute again (the record of the last counted minute now survives logout until the minute has passed), which had let a script fill the bank in minutes. The source word now picks among items that teach, preferring one that covers the skill, so "study medical medicine" finds the chip rather than the medical kit. Skill names with "&" or "_" are accepted. Printed sources (paper, such as the survival guide) need no reader. Clearer replies for an amount below one step's cost; oversized amounts are clamped. Startup refuses chips that teach body skills. Help and command text no longer hard-code numbers or terminal locations; `help insight` says anyone can read chips at a terminal.

## 2026-12-09T19:34:58Z | Code
**Files:** `src/game/group.rs` (new), `src/game/teaching.rs` (new), `src/game/training.rs`, `src/game/mod.rs`, `src/game/skills.rs`, `src/skills.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/help.rs`, `data/world/skills.json`, `data/world/help.json`, `design/skills.md`, `docs/architecture.md`, `AGENTS.md`, `planning/roadmap.md`
**Description:** Groups and teaching, as the user decided. Groups are a core feature in their own module: `group`, `group invite <player>`, `group accept`, `group leave`; the first member leads; groups last while members are online. Teaching is practice beside someone who knows how, not a timed session: `teach <player> <skill>` to a group member more than 30 points behind, `teach accept`, `teach stop`. While teacher and student are in the same place, each real use of the skill has its gain chance multiplied (3×, `training.teaching`), up to 30 below the teacher and 1.0 point per skill per real day (saved as `taught`). Any skill that gains through use is teachable this way. Design records the plan for teachers in the world (NPCs, creatures, ruins) carrying a `teaches` block and `learn` spending Insight; not built.

## 2026-12-09T19:39:11Z | Fix
**Files:** `src/game/group.rs`, `src/game/teaching.rs`, `src/game/training.rs`, `src/game/study.rs`, `src/game/mod.rs`, `src/skills.rs`, `src/commands/registry.rs`, `src/commands/mod.rs`
**Description:** Fixes from the code review of groups and teaching. Logging in again from a new connection now keeps the player's group, invitations and lessons (they moved with the client id). An invitation lapses if the inviter has since joined a group they do not lead, so nobody joins a group its leader never invited them to. Members are told when the lead passes on or the group breaks up. Lessons live in a `Lessons` type with private fields. `teach` refuses lessons that cannot help (a skill the student cannot use untrained, or one needing Attunement they lack). Typed skill names are escaped in replies (teach and study). `daily_points` must give at least 0.1. `group` and `teach` reject malformed forms at parse time. Help says a server restart ends groups.

## 2026-12-09T19:51:19Z | Code
**Files:** `tools/mudplay/server.py` (new), `tools/mudplay/mudproto.py` (new), `tools/mudplay/test_mudproto.py` (new), `tools/mudplay/README.md` (new), `.mcp.json` (new), `AGENTS.md`
**Description:** At the user's request, a way for an agent to play the game: mudplay, an MCP server registered for Claude Code in `.mcp.json` (run with `uv`, which fetches the `mcp` library; pinned below 2, whose API changed). Tools: connect, send, read, state, disconnect, sessions_open. Each session is a telnet connection held open in the background, so output between turns is kept; several sessions at once let one agent play two characters. It accepts GMCP and keeps the latest values as state (item lists by location, skills by group) plus recent events; reports a 120×200 window and presses Enter at --More-- so whole replies come back. Fixes from its code review: tools run in threads so one long wait does not block the others; UTF-8 and ANSI sequences split across packets are joined; disconnect shuts the socket down; text-only quiet detection; line breaks in a command refused; a failed login closes its session. The telnet parser is its own module with 10 unit tests. Verified through a real MCP client: bad and good login, paging, state, concurrency, disconnect.

## 2026-12-09T20:53:50Z | Code
**Files:** `src/game/set.rs` (new), `src/game/mod.rs`, `src/bin/rustmud/playing.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`
**Description:** At the user's request, the first of a set of admin commands: `set <player> <attribute> <value>` (Admin only) changes an online player's stats (str..cha, 1 to the stat maximum), any skill by name (0-100, tenths), hp and stamina (up to the maximum), Insight, and attunement, exposure, friction and composure (0-100). Stat, Conditioning and other skill changes refit maximum health and stamina. The player is told, the change is logged to stderr as "ADMIN SET", and a skill total over the cap is allowed but reported. Wanted so test characters can be set up to teach. Verified live: a non-admin is refused. Roles (owner, admin, dev, immortal, moderator) are still to be designed.

## 2026-12-09T20:56:58Z | Fix
**Files:** `src/game/set.rs`
**Description:** Fixes from the code review of `set`. Stats match only by exact short or full name, so a skill prefix such as "const" (Construction) no longer sets CON. Stat changes are refused for characters still waiting on point-buy, whose sheet would replace them. Gauges are stored to one decimal, as shown. Cap warnings: skills at or over the cap (practice is already blocked at it), the stat total at or over its cap, and only after a change of that kind. Not changed: like the other admin commands, `set` is handled in the connection layer, where the session's permissions are, so it is tested through `cmd_set` rather than `execute()`.

## 2026-12-09T21:01:44Z | Code
**Files:** `src/game/movement.rs`, `src/game/mod.rs`, `src/game/comms.rs`, `src/bin/rustmud/playing.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`
**Description:** At the user's request, `goto` (and `teleport`) take a player's name as well as a room number or area coordinates: `goto ashvarga` moves an admin to where that online player is. Admin only, like the rest of teleport.

## 2026-12-09T21:03:48Z | Fix
**Files:** `src/game/movement.rs`, `src/game/comms.rs`
**Description:** Fixes from the code review of `goto <player>`: going to a player already in the same place says so instead of redrawing the room and forgetting `last_area`; `goto <own name>` says "That's you."; the not-online reply capitalises the name; the test moved to movement.rs beside the function. Not changed: the Admin check lives in the connection layer with the other admin commands, so it has no unit test; verified live instead (a non-admin is refused).

## 2026-12-09T21:08:18Z | Fix
**Files:** `src/game/mod.rs`, `src/game/look.rs`, `src/gmcp.rs`
**Description:** Found by the user after `goto ashvarga`: rooms and areas never listed other players, only NPCs and creatures, so two players in one room could not see each other (arrivals were announced, but `look` showed nobody). Room and area listings now show "<Name> is here." for each other player, after NPCs and before creatures. The list of players in a place is one GameState method shared by the room text and GMCP Room.Players. Verified live with two characters in the Records Room.

## 2026-12-09T21:14:50Z | Fix
**Files:** `src/bin/rustmud/restore.rs`, `src/gmcp.rs`
**Description:** Fixes from the code review of the room listing: a player whose character file is missing at login gets a capitalised fallback name (it now appears in "<Name> is here."), and a stray blank line left in gmcp.rs is removed. Teaching also verified live with two agent-played characters: Tamsin's Navigation rose 0.0 to 0.2 on gate trips beside Ashvarga, who was told each time.

## 2026-12-09T21:22:49Z | Code
**Files:** `src/roles.rs` (new), `src/game/roles.rs` (new), `design/roles.md` (new), `src/persist.rs`, `src/mob/player.rs`, `src/game/mod.rs`, `src/game/admin.rs`, `src/game/set.rs`, `src/game/look.rs`, `src/describe.rs`, `src/lib.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/bin/rustmud/{main,playing,session,restore,characters,startup}.rs`, `AGENTS.md`, `docs/architecture.md`
**Description:** Roles and permissions, as the user decided (standard RBAC). Permissions are a fixed list in code (set, teleport, shutdown, reboot, build, events, see_hidden, ai_unlimited, roles); roles are named sets of them, made at runtime and saved in `data/state/roles.json` (admin, dev and builder to start). Characters hold any number of roles; `GameState::can` checks the current roles, so changes apply at once. The built-in owner role holds every permission and cannot be edited, deleted, given or taken; the first character on a server is the owner. Nobody can grant a permission, or assign, remove or delete a role, with permissions they do not hold. `role` lists, creates, deletes, grants, revokes, assigns and removes (online or offline characters) and shows who holds a role; every change is logged. Older character files' permissions convert on load (admin to owner, dev, builder; remort and monitor dropped). Sessions no longer carry permissions, so set, goto/teleport, the event log and the builder tools now run through `execute()` and are tested there; only shutdown and the reboots stay in the connection layer.

## 2026-12-09T21:26:26Z | Fix
**Files:** `src/game/roles.rs`, `src/roles.rs`, `src/game/mod.rs`, `src/bin/rustmud/restore.rs`, `design/roles.md`
**Description:** Fixes from the code review of roles. Deleting a role takes it from every character (online and in their files), so a later role with the same name is not inherited; leftovers are dropped at login. `role assign|remove` accepts only plain character ids (lowercase letters) whose file has that id, so a path such as "../wiped/..." can no longer load an old copy and write it over a live character. `role grant|revoke` also needs every permission the target role has, so a junior manager cannot weaken roles above them. An unknown permission in roles.json is skipped with a warning instead of stopping startup. Tests point the roles file and characters folder at a temporary folder (in `GameState::new` under test), so no test can write real data. The role's existence is checked before permissions, and a stale comment in `run()` was corrected.

## 2026-12-09T21:31:59Z | Config
**Files:** `.gitignore`
**Description:** Ignore `__pycache__/`, which the mudplay MCP server's Python creates each time Claude Code starts it.

## 2026-12-09T21:33:16Z | Config
**Files:** `src/roles.rs`, `data/world/roles.json` (new), `design/roles.md`, `AGENTS.md`, `docs/architecture.md`
**Description:** At the user's request, roles are treated like the world files: the roles file moves from `data/state/roles.json` (live state, ignored) to `data/world/roles.json`, committed with the other world definitions, and `role` changes are committed like any world edit. The shipped file holds the starting roles (admin, dev, builder) in the format the game writes, which a test checks. No role had been changed yet, so nothing needed carrying over.

## 2026-12-09T22:06:26Z | Fix
**Files:** `src/instance.rs` (new), `src/roles.rs`, `src/game/mod.rs`, `src/game/teaching.rs`, `src/lib.rs`, `src/bin/gateway.rs`, `src/bin/rustmud/{main,server,playing,characters,startup}.rs`, `.gitignore`, `AGENTS.md`, `Running.md`, `docs/architecture.md`, `design/roles.md`
**Description:** Batch 1 of the 2026-12-09 full review (server safety). Losing the gateway now resets every client-keyed map, including groups and lessons (`GameState::drop_all_connections`), so new players given reused client numbers no longer inherit strangers' groups or lessons. The game and the gateway each take a lock in `data/run/` at start, so a second game cannot overwrite the live world save and a second gateway cannot delete the running one's socket. The socket moved from `/tmp/rustmud.sock` to `data/run/rustmud.sock`, in a folder limited to the server's user, so no other local user can stand in for the gateway and log in as any character. A panic in a command is caught and logged (`execute_caught`) instead of ending the game unsaved. Character creation stops, and returns to the name prompt, if the character or account file cannot be written. The owner role now goes to the first character on the server, with its account recorded in `data/state/owner.json` (older servers get the record at startup); deleting the owner character no longer hands ownership to the next stranger, and unreadable files mean no owner (it failed open before). The roles-file test no longer pins the file's contents to the starting roles, so in-game role changes do not break `cargo test`. A stale comment about creatures moving on the clock tick was corrected.

## 2026-12-09T22:11:09Z | Fix
**Files:** `src/roles.rs`, `src/persist.rs`, `src/instance.rs`, `src/game/mod.rs`, `src/bin/rustmud/{characters,startup}.rs`, `.gitignore`, `design/roles.md`
**Description:** Fixes from the code review of batch 1. `data/state/owner.json` is ignored by git like the rest of the live state. The run-folder owner check compares with the process's own user (a file it just made in the folder), not the repo root's owner. The owner rule fails closed on any unreadable or unparseable character file, counts only `.json` files (a leftover `.tmp` no longer blocks the first owner), honours older `permissions` through the shared `persist::read_character`, ignores a record naming an account that no longer exists (after a wipe), and refuses to pick when several accounts hold the owner role. After a caught panic the player's pending notes are dropped; the trade-off (a half-made change may be saved, against losing everyone's progress) is written on `execute_caught`, which now has its own test. The "Returns (output, keep_playing)" note is back on `execute`.

## 2026-12-09T22:35:44Z | Fix
**Files:** `src/ai.rs`, `src/describe.rs`, `src/creation.rs`, `src/game/mod.rs`, `src/bin/rustmud/{characters,server}.rs`, `data/world/ai.json`, `design/ai.md`
**Description:** Batch 2 of the 2026-12-09 full review (AI descriptions and growth). The description prompt no longer invites invented features: it drops the "hands, marks, scars" checklist and "choose what makes the person distinct", forbids adding any scar, mark, tattoo, callus or injury the appearance or facts do not state, says the profession and belongings say nothing about the body, and asks for one to three sentences; temperature lowered from 0.9 to 0.6. Tried with nine real DeepSeek calls on three sample characters (Medical, Military, Engineering): none added a feature, and a chosen eyebrow ring appeared every time. The word-list fallback is now built from the character's appearance and never adds a scar or mark. Retried first descriptions count against the hourly limit, and after three failures in a row the creation facts are set aside with a message. During creation only one description call is out at a time; a newer one waits for the reply. Request timestamps are pruned on the clock tick and capped for exempt players. Generated creature types are saved only while a living creature uses them, and a saved one never replaces a world-data creature with the same id.

## 2026-12-09T22:40:54Z | Fix
**Files:** `src/describe.rs`, `src/creation.rs`, `src/ai.rs`, `src/persist.rs`, `src/mob/player.rs`, `src/game/mod.rs`, `src/bin/rustmud/characters.rs`, `design/ai.md`, `docs/architecture.md`
**Description:** Fixes from the code review of batch 2. First-description tries are counted when sent and saved with the character (`description_tries`), so leaving before the reply or restarting no longer resets them, and the cap applies whether or not a stand-in exists; the in-memory counter map is gone. During creation, `back` and `skip` drop a request still waiting to go out, so nothing is sent or counted after the player moves on; a reply frees its draft by request number even after a rename or a taken name, and `restart` keeps the in-flight request. The fallback says "late teens" for ages 18-19, and lists the appearance plainly when the player typed their own words for a trait.

## 2026-12-09T23:18:04Z | Fix
**Files:** `src/game/look.rs`, `src/game/ohelp.rs`, `src/game/mod.rs`, `src/gmcp.rs`, `src/color.rs`, `src/commands/{mod,registry}.rs`, `src/bin/rustmud/{main,playing}.rs`, `docs/adding-commands.md`, `design/gmcp.md`, `AGENTS.md`, `docs/architecture.md`
**Description:** Batch 3 of the 2026-12-09 full review (commands and help). `quit`/`exit` quit only on their own, so `exit north` no longer ends the session. `look <dir>` uses the same exits as the Exits line (gateways included) and names the way out from a building. `ohelp -desc` ignores case. `tell` and `whisper` split on any whitespace. Bare `enter` asks which way; `wmap` takes no arguments. GMCP `Comm.Channel.Players` lists `faction` only on the asker's own entry, so it no longer marks rivals. Player text loses Unicode format characters and line/paragraph separators (right-to-left overrides, zero-width characters). Staff help labels name permissions. The shutdown/reboot permission rules come from one tested library function, `server_command_perm`, used by the connection layer. `docs/adding-commands.md` shows the current permission checks. Tests added for parse (enter, wmap, reboot, quit with a direction, tabs) and behaviour through `execute()` (look in a direction, drink, ooc, ohelp, wmap, teleport and event log permissions). The user decided all help stays visible to everyone, so help is not filtered; `ohelp` stays open under the same rule.

## 2026-12-09T23:21:41Z | Fix
**Files:** `src/color.rs`, `src/game/{mod,look,ohelp}.rs`, `src/commands/{mod,registry}.rs`, `src/bin/rustmud/{main,playing}.rs`, `docs/adding-commands.md`
**Description:** Fixes from the code review of batch 3. `exit` is its own command: outdoors it quits as before, but inside a building it names the way out instead of ending the session (`resolve_exit`). Server-command checks fail closed (`may_run_server_command`: a server command missing from `server_command_perm` is refused to everyone), and the guide says to add new ones there. The invisible-character filter keeps the zero-width joiners that emoji and Persian or Indic text need, and also drops tag characters, Hangul fillers and the soft hyphen. `look <dir>` names a gateway that has no direction (walking reaches it from any side), keeps the "nowhere" bug message for a missing area, and answers for a room exit to a missing room. The `quit` refusal is worded neutrally; `ohelp -desc` lowercases its search once.

## 2026-12-10T00:10:42Z | Fix
**Files:** `src/bin/rustmud/startup.rs`, `src/world/{mod,loader,mob_gen,hex,object,room}.rs`, `data/objects/creature_parts.json`, `src/game/{items,look,containers,search,mod}.rs`, `src/gmcp.rs`, `src/npcs.rs`, `src/skills.rs`, `data/world/skills.json`, `src/commands/{mod,registry}.rs`, `design/{objects,skills,fixtures}.md`, `AGENTS.md`, `docs/architecture.md`
**Description:** Batch 4 of the 2026-12-09 full review (world data and items). `restore_floor` lets the data files decide a floor's fixtures: saved copies keep their state up to the number placed, extra copies (a fixture moved in the data) and objects of deleted templates are dropped and logged at startup. Eight creature-part templates added for the loot `mob_gen` drops; startup refuses missing generated loot, and validation names creature loot that is not an object. World load rejects outdoor up/down exits, building exits that do not lead back through their own gateway in the opposite direction, and unknown keys in zone and building files. Stacks merge only when condition, state, owner and properties match; picking up part of a bonded stack binds it; the QUEST flag counts like the quest category. Corrected the `HexCoord::neighbors` comment. At the user's request, implemented HIDDEN: hidden objects are left out of look, get, examine, containers and GMCP room items, and hidden gear out of examining someone else, until the player finds them with the new `search` command (a Perception check). Finds are per character and not saved; dropping one counts as found; `see_hidden` staff see all.

## 2026-12-10T00:13:56Z | Feature
**Files:** `src/world/{object,mod}.rs`, `src/clock.rs`, `data/world/clock.json`, `src/game/{items,mod}.rs`, `design/{game-clock,objects}.md`
**Description:** Dropped items decay, as the user decided. Dropping stamps `dropped_at` (game time) on the instance; each clock tick `World::decay_dropped` removes items dropped `dropped_item_game_days` (default 2) or more game days ago. Picking up clears the stamp. Quest, bonded or bound items and anything with contents never decay; items placed by the world files have no stamp, and dropped stacks merge only with dropped stacks so a placed stack never starts decaying.

## 2026-12-10T00:20:20Z | Fix
**Files:** `src/game/{search,items,containers,mod}.rs`, `src/world/mod.rs`, `src/clock.rs`, `src/skills.rs`, `data/world/skills.json`, `design/{objects,skills,fixtures}.md`
**Description:** Fixes from the code review of batch 4. `search` trains Perception the same way whether or not anything is hidden (a gain no longer betrays a cache) and allows one search per place per `search_cooldown_secs` (60). A drop never merges into a stack the dropper has not found. `mark_found` records only hidden objects; finds are forgotten when the item is picked up or decays (`decay_dropped` returns the ids), and the map is private to the game module. Adding to a dropped stack keeps its older drop time. `dropped_item_game_days` 0 is refused. `find_container` no longer clones the floor. World loading refuses HIDDEN on fixtures until exits, terminals and lockers honour it.

## 2026-12-10T01:07:53Z | Fix
**Files:** `src/skills.rs`, `src/game/{skills,teaching,set,movement,comms,mod}.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/bin/rustmud/{auth,session,server,saves,main}.rs`, `src/commands/registry.rs`, `data/world/help.json`, `design/{skills,world-structure}.md`, `docs/architecture.md`
**Description:** Batch 5 of the 2026-12-09 full review (characters and saves). Saved skills that `skills.json` no longer defines are kept out of play but written back on every save (`Player.unknown_skills`). `teach stop` also withdraws offers, and the other side is told; a teacher whose offer or lesson is replaced by another teacher's is told. A skill set to 0 while set to rise leaves no entry. The unused `last_area` is removed (older saves still load). Help for `pointbuy` no longer hard-codes 8 and 15; teaching help and the training topic say days start at midnight UTC; the skills design's data section describes the current settings and save fields. The world save is skipped when nothing but the clock's `seen_ms` changed. Lines typed while a password check runs are held (up to five) and replayed once past the password prompts, never into one. Account creation falls back to `create_new` where hard links are unsupported.

## 2026-12-10T01:19:40Z | Feature
**Files:** `src/carrying.rs` (new), `src/lib.rs`, `src/stats.rs`, `src/help.rs`, `src/world/{object,loader}.rs`, `src/game/{items,containers,training,look,ohelp,equipment,test_support,mod}.rs`, `data/world/{stats,help}.json`, `data/objects/*.json`, `data/buildings/{firstfall,shuttle_perihelion}.json`, `design/{objects,player-stats,skills}.md`, `docs/architecture.md`
**Description:** Weight and volume, at the user's request. `bulk` is renamed `volume` in code and data (the old key still loads). Weights per class and the carry limit (20 kg + 3 kg × STR + 0.2 kg per Hauling point) are in `carrying` in `stats.json`, checked at startup. `get` from the floor and taking from the locker refuse what would go over the limit, taking as much of a stack as fits; `inventory` shows load against limit. Container `capacity` is now room in volume points (tiny 1 … huge 400), and a container takes nothing bigger than its own size class; `put` refuses what is too big or has no room, and puts in as much of a stack as fits. Shipped containers re-sized (belt pouch 30 … cargo locker 2000). Walking outdoors with at least half the limit trains Hauling. `examine` says how full a carried container is; `ohelp` shows a container's room; new `help carrying` topic.

## 2026-12-10T01:28:29Z | Fix
**Files:** `src/commands/mod.rs`, `src/game/{study,training,containers,movement,test_support,mod}.rs`, `src/bin/rustmud/server.rs`, `src/persist.rs`, `src/stats.rs`, `src/world/loader.rs`, `data/world/help.json`, `design/skills.md`
**Description:** Insight keepalive tightened, as the user chose (option 2): a minute earns toward Insight only through a command that does something (`Command::acts`: moving, handling items, talking, searching, studying), and not when it is the same command as the last one that counted; looking, lists, settings and staff commands earn nothing. Fixes from the code review of batch 5 and weight/volume: taking a stack from the locker takes as many as can be carried, and refused items and the rest of a stack keep their places in the locker; held typed-ahead lines stop replaying as soon as the session is back at a login or password prompt; a failed account write on the no-hard-link fallback removes the partial file; `hauling_from` must be above 0; a stale comment about `last_area` removed; field alignment after the rename. Fixes from the second review: held typed-ahead lines are dropped when the gateway reconnects (a new gateway reuses client ids); a move counts toward Insight whenever the player changes place, however often it repeats, and one that goes nowhere does not; an unchanged world is still written every 10 minutes and always at shutdown or reboot (`final_save`), so the clock's `seen_ms` on disk keeps catching a host clock that steps back; weight and volume sums saturate instead of overflowing.

## 2026-12-22T19:13:45Z | Planning
**Files:** `planning/roadmap.md`
**Description:** Added a Phase 7 note for the in-MUD `bot` command / AI harness idea to revisit with concrete requirements (multi-turn/tool calling in `src/ai.rs`, bounded loop with cancel, permission scoping, and open questions on audience, write/OLC tools, caps, and overlap with `tools/mudplay/`).

## 2026-12-22T19:18:01Z | Feature
**Files:** `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/game/admin.rs`, `src/persist.rs`
**Description:** Added admin commands `players` (requires `roles`, `full_word_only`) to list all online and offline characters with account, location, and roles, and `delchar <player> [confirm]` (requires `shutdown`, `full_word_only`) to permanently delete an offline non-owner character, removing its account reference, files, and bound items after confirmation. Added `persist::ACCOUNTS_DIR` and `GameState.{accounts_dir,players_dir}` so tests use temp folders. Verified with `cargo test` (all 980 tests passing).

## 2026-12-22T19:23:12Z | Enhancement
**Files:** `src/game/admin.rs`
**Description:** Added color tags to the `players` admin command output (cyan online / white offline names, green online / dim offline status, yellow for owner/admin roles, cyan for other roles, red for unreadable files) while preserving column alignment. Updated the `players` test to strip color tags before matching text. Rebuilt and restarted `rustmud`.

## 2026-12-22T19:24:03Z | Feature
**Files:** `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/game/admin.rs`
**Description:** Added admin command `set_password <account> <password>` (requires `shutdown`, `full_word_only`, preserves password case in `commands::parse`). Validates account id (alphanumeric/underscore only), checks account exists and password is at least 8 characters, hashes with argon2id via `persist::hash_password`, and logs the reset without the password. Verified with `cargo test --lib commands` and `cargo test --lib game::admin`.

## 2026-12-22T19:26:29Z | Feature
**Files:** `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/game/admin.rs`
**Description:** Added player command `password <current> <new>` (`full_word_only`, preserves case for both passwords in `commands::parse`). Verifies the current password, enforces 8+ characters and a different new password, updates the argon2id hash on the player's account, and logs the change without either password. Verified with `cargo test --lib commands` and `cargo test --lib game::admin`.

## 2026-12-22T19:32:59Z | Feature
**Files:** `.gitignore`, `src/game/mod.rs`, `src/bin/rustmud/server.rs`, `src/bin/rustmud/characters.rs`
**Description:** Added `agents/` to `.gitignore` to keep local test credentials untracked. Added `GameState.client_ips` (populated on `GameMsg::Connect` with the raw IP including loopback, removed on disconnect, cleared in `drop_all_connections`) and made `GameState::push_outbox` public. Updated `report_login` to alert every other online player with the `events` permission using `[EVENT] Login: <player> (account: <account>, ip: <ip>)`. Added a unit test verifying alert routing and contents.

## 2026-12-22T19:35:01Z | Feature
**Files:** `src/game/mod.rs`, `src/bin/rustmud/characters.rs`, `src/game/admin.rs`
**Description:** Extracted `GameState::alert_events` and added logout alerts in `GameState::remove_player` with the same format as login alerts (`[EVENT] Logout: <player> (account: <account>, ip: <ip>)`), delivered to every other online player with the `events` permission. Added a unit test verifying logout alert routing and contents.

## 2026-12-22T19:39:17Z | Feature
**Files:** `src/skills.rs`, `src/world/{npc_template,object,mob_template,loader,mob_gen}.rs`, `src/mob/{mod,monster}.rs`, `src/npcs.rs`, `src/game/{learn.rs (new),mod.rs,teaching.rs,training.rs,containers.rs,test_support.rs}`, `src/commands/{mod,registry}.rs`, `src/bin/rustmud/startup.rs`, `data/npcs/{fatima,maren,priya,westing}.json`, `design/skills.md`
**Description:** Built world/NPC teachers (`learn [<skill> from <teacher> [insight]]`). Added shared `Teaches`/`TeacherNeeds` structs on NPC, object, and monster templates with startup validation (`SkillsConfig::teaches_problems`). `learn` lists teachers here (NPCs, objects/fixtures, creatures) and spends Insight at `specialist_cost` up to 30 below the teacher's value, enforcing Attunement gates on both teacher and skill, `Raise` trend, cap room, and the daily limit shared with player-to-player `teach` (`Taught::add_tenths`). Wired `teaches` into all four shipped NPCs (Fatima, Maren, Priya, Westing) and marked world teachers as built in `design/skills.md`.

## 2026-12-22T20:44:52Z | Docs
**Files:** `src/commands/registry.rs`, `data/world/help.json`
**Description:** Added `learn` to `See also:` on `teach` and `Training`, and updated `Training` help text to remove the stale note that world/NPC teachers are not built yet (now references `help learn`). Verified with `cargo test --lib help` and `every_command_has_details_within_eighty_columns`.

## 2026-12-22T20:50:52Z | Feature
**Files:** `src/npcs.rs`
**Description:** Added built-in `ask <npc> teach` trigger (also matching `teaching`, `train`, `training`, `lessons`, `learn`, `teach me`, `what can you teach`, `what do you teach`). NPCs with a `teaches` block reply with the skills they teach, their ceiling (`value - below_teacher`), any Attunement gate, and the `learn` usage, and record the `teach` topic in `NpcHistory`. Non-teaching NPCs fall through to normal topics/fallback. Added a unit test verifying the trigger and reply formatting.

## 2026-12-22T20:51:21Z | Docs
**Files:** `src/commands/registry.rs`
**Description:** Updated `help learn` details to mention NPCs/objects/creatures, `ask <npc> teach`, and `See also: study, teach, ask, help insight`. Verified 80-column width and rebuilt/restarted `rustmud`.

## 2026-12-22T22:29:24Z | Design
**Files:** `design/mobs.md`
**Description:** Drafted the mob ecology design doc covering region-based dynamic spawning (no classic spawn points), species vs. individual state, life cycle stages (Juvenile, Adult, Elder, natural death), mating/offspring with carrying capacity and cooldowns, minimal outdoor wandering, phased build order, and open design questions to settle before coding.

## 2026-12-22T22:40:30Z | Feature
**Files:** `src/world/{mob_template,zone,loader,mob_gen,mod}.rs`, `src/mob/{monster,mod}.rs`, `src/persist.rs`, `src/game/{ecology.rs (new),mod.rs}`, `src/bin/rustmud/startup.rs`, `design/mobs.md`
**Description:** Implemented Phase 1 of mob ecology (`design/mobs.md`). Added `LifeStage` (Juvenile/Adult/Elder with HP scaling and display prefixes) and `Lifecycle` (tier-based defaults: fast childhood, long adulthood) on `MonsterTemplate`, plus age, stage, mate cooldown, and parent IDs on `MonsterInstance`. Added zone-level `spawn_pool` and `carrying_capacity` to `Zone`/`ZoneFile` (zones specify *what* can spawn, never *where*). Added `SavedMonster` persistence in `WorldSave` (`data/save/state.json`). Created `src/game/ecology.rs` ticking on `GameState::tick()` (active server time only, no offline catch-up): aging, stage transitions, natural death, any-two-adults mating with offspring and cooldowns, and wildness-weighted region spawning. All 992 tests pass; rebuilt and restarted `rustmud`.

## 2026-12-22T22:52:13Z | World
**Files:** `data/zones/003_debris.json`, `data/zones/004_coast.json`, `data/zones/005_interior.json`
**Description:** Expanded all three outer zones from single-area stubs to 5 connected outdoor areas each (following `.agents/skills/room-building/SKILL.md` and `memory/lore_biology.md`), with `biome_origin`, `coherence`, `carrying_capacity`, `spawn_pool`, and 2 alien species per zone (`ash_grazer`, `slag_scavenger`; `brine_tripod`, `reed_stalker`; `canopy_strider`, `field_prowler`). Verified with `World::validate()` (`load_world_succeeds_and_passes_validation` passed) and restarted `rustmud`.

## 2026-12-22T23:34:44Z | Feature
**Files:** `src/game/{blaze.rs (new),mod.rs}`, `src/world/{mod,room}.rs`, `src/persist.rs`, `src/commands/{mod,registry}.rs`, `src/bin/rustmud/startup.rs`, `data/zones/{003_debris,004_coast,005_interior}.json`
**Description:** Added `blaze <direction>` (8 horizontal directions; no `up`/`down` outdoors) to forge new `Pristine` areas inside the current zone up to `zone.radius_steps`, with two-way exits, biome/coherence-matched descriptions following `room-building` rules, Navigation/Conditioning training, and `WorldSave.blazed_areas` persistence across restarts. Set `radius_steps: 5` on all three outer zones and derived `Serialize`/`Deserialize` on `Direction`.

## 2026-12-22T23:46:31Z | Feature
**Files:** `src/ai.rs`, `src/describe.rs`, `src/game/{blaze,mod}.rs`, `src/bin/rustmud/server.rs`, `data/world/ai.json`
**Description:** Upgraded `blaze <direction>` to run asynchronously with an LLM call (`area_description` in `data/world/ai.json`, `Purpose::BlazeArea`) hidden behind varied trail-clearing beats (~1.5s interval in `server.rs`). Players see varied start/mid chopping messages while waiting, and the new `Pristine` area with two-way exits is created only when the AI reply arrives (or falls back to the biome template), notifying `"You have cleared a way <dir> toward <name>."` and training Navigation/Conditioning.

## 2026-12-22T23:50:11Z | Feature
**Files:** `src/world/object.rs`, `src/game/ohelp.rs`, `src/game/blaze.rs`, `data/objects/weapons.json`
**Description:** Added `ObjectFlag::ClearingTool` (`"CLEARING_TOOL"`) and tagged `machete` and `glass_knife` in `data/objects/weapons.json`. Updated `blaze <direction>` to require a carried or wielded `ClearingTool` (checking main hand, off hand, then inventory) and use its actual name in the start message. Added `CLEARING_TOOL` to `ohelp` flag formatting and updated the `blaze` test.

## 2026-12-22T23:52:13Z | Feature
**Files:** `src/commands/{mod,registry}.rs`, `src/game/{admin,ohelp,mod}.rs`
**Description:** Added admin/builder commands `osearch <text> | -flag <flag> | -cat <cat> | -mat <mat> | -slot <slot>` (requires `build`, reuses `ohelp` label helpers) and `give [<player>] <template_id> [count]` (requires `set`, `full_word_only`, spawns up to 20 copies or merges into stacks). Added unit tests verifying permissions, flag search, and item spawning.

## 2026-12-22T23:53:04Z | Polish
**Files:** `src/commands/mod.rs`
**Description:** Sorted commands alphabetically by name within each category in `help_text(None)`. Verified with `cargo test --lib commands` and rebuilt/restarted `rustmud`.

## 2026-12-22T23:55:43Z | Enhancement
**Files:** `src/game/admin.rs`, `src/commands/registry.rs`
**Description:** Bare `osearch -flag`, `-cat`, `-mat`, and `-slot` now list all valid sorted options, and `help osearch` documents every flag, category, material, and equip slot value. Updated the `osearch` unit test and verified help width stays within 80 columns.

## 2026-12-22T23:57:13Z | Polish
**Files:** `src/commands/mod.rs`
**Description:** Styled `help` output with color tags and box-drawing separators: bright white headers, dim horizontal rules, yellow category headings with trailing rules, bright cyan command names with dim aliases (padding computed before tags), yellow `[perm]` tags, and a dim footer hint. Updated `full_help_list_fits_eighty_columns` to strip color tags before measuring width.

## 2026-12-22T23:58:37Z | Docs
**Files:** `design/coloring.md` (new), `AGENTS.md`, `src/commands/{mod,registry}.rs`
**Description:** Created `design/coloring.md` defining the standard `{tag}` color palette and layout rules for UI, lists, and help pages (referenced from `AGENTS.md`). Extended `help_label()` to colorize `Filters` lines in cyan and `-flag`/`-cat`/`-mat`/`-slot` switches in yellow, and spaced out `help osearch` option blocks for readability. Passed `cargo test --lib commands` (220/220) and rebuilt/restarted `rustmud`.

## 2026-12-22T23:59:42Z | Polish
**Files:** `src/bin/rustmud/restore.rs`
**Description:** Styled `Welcome back, <name>!` in bold cyan (`{*}{C}...{/}`). Rebuilt and restarted `rustmud`.

## 2026-12-23T00:00:13Z | Polish
**Files:** `src/bin/gateway.rs`, `src/bin/rustmud/server.rs`
**Description:** Styled `[Game is rebooting. Please wait...]` (via `colorize(..., true)` in `gateway.rs`) and `Game is rebooting. Reconnect to continue.` (`server.rs`) in bold cyan (`{*}{C}...{/}`). Rebuilt both binaries and restarted `rustmud` (kept `gateway` up to avoid dropping active connections).

## 2026-12-23T00:03:39Z | Content
**Files:** `data/objects/weapons.json`
**Description:** Added six `CLEARING_TOOL` objects: `camping_hatchet`, `firemans_axe`, `woodcutters_axe`, `tactical_hatchet`, `woodmans_knife`, and `brush_saw` (electric colony-cell clearing saw). Validated with `load_world_succeeds_and_passes_validation` and restarted `rustmud`.

## 2026-12-23T00:11:13Z | Polish
**Files:** `src/bin/gateway.rs`, `src/bin/rustmud/server.rs`
**Description:** Changed reboot messages (`[Game is rebooting. Please wait...]` and `Game is rebooting. Reconnect to continue.`) from bold cyan to bold red (`{*}{R}...{/}`). Rebuilt and restarted both `gateway` and `rustmud` so the change takes effect immediately.

## 2026-12-23T00:19:28Z | Feature
**Files:** `src/commands/{mod,registry}.rs`, `src/game/{admin,mod}.rs`
**Description:** Added builder/admin inspection commands `moblist [here | <q> <r>]` (lists live creatures with ID, color-coded life stage, template, HP, location, and age in game days, world-wide or filtered to a zone) and `mobtemplates` (alias `mobt`; lists all static and generated templates with tier, HP range, live count, and flags). Styled per `design/coloring.md`. Verified with `cargo test --lib commands` (220/220) and `cargo test --lib game::admin` (11/11).

## 2026-12-23T00:22:58Z | Fix
**Files:** `src/game/mod.rs`, `src/bin/rustmud/startup.rs`, `src/game/admin.rs`
**Description:** Fixes from the pre-commit deep code review of uncommitted changes. Moved `blazed_areas` restoration (`restore_blazed_areas_into`) before the `area_objects`/`area_evolution` restore loop in `startup.rs`, so items dropped and traffic evolution on blazed areas survive restarts. Escaped user-supplied query text with `escape_player_text` in `cmd_osearch`. Full `cargo test` passed (996 tests: 957 lib + 11 gateway + 28 rustmud) and `cargo build` succeeded.

## 2026-12-23T09:50:44Z | Design
**Files:** `design/combat.md` (new)
**Description:** Drafted the combat and organic mob stats design doc: classic auto-attack rounds, unified 6 stats (`STR`/`DEX`/`CON`/`INT`/`WIS`/`CHA`) shared between players and mobs with species stat ranges and individual rolls, emergent intelligence tiers (`INT > 8` breakout chance, `10+` tools/weapons, `15+` custom gear), mob coherence/field abilities, Phase 1–4 build order, and 3 remaining open questions.

## 2026-12-23T10:02:28Z | Feature
**Files:** `design/combat.md`, `src/world/{mob_template,mob_gen,mod}.rs`, `src/mob/{monster,player,mod}.rs`, `src/persist.rs`, `src/game/{combat.rs (new),mod.rs,movement.rs,admin.rs,ecology.rs}`, `src/commands/{mod,registry}.rs`, `src/bin/rustmud/server.rs`
**Description:** Implemented Phase 1 of combat and organic mob stats (`design/combat.md`). Added unified 6-stat `MobStats` + `coherence` with tier/template `StatRanges` and rare `INT > 8` breakout rolls (doubled in high coherence / coherence tier), persisted on `SavedMonster` alongside individual grudge `memory`. Added `kill` (alias `attack`), `flee [dir]`, and `consider`, a 2-second `PULSE_VIOLENCE` tick in `server.rs`, pack help (`calls_for_help` or `INT >= 5`), smart `INT >= 10` aggro using `consider`, weapon/`Tactics` skill training, mob fleeing, loot drops, and Phase 1 safe respawn. Added `[int:<n>]` badge in `moblist` for clever mobs (`INT >= 9`).

## 2026-12-23T10:07:44Z | Planning
**Files:** `planning/roadmap.md`
**Description:** Added a Phase 2 note for random character creation (option for a fully random character plus per-step randomize options).

## 2026-12-23T10:09:59Z | Planning
**Files:** `planning/roadmap.md`
**Description:** Added a Phase 2 note for character creation data chip categories: rename "biology" to "Kepler-442b Biology" or split into Earth Biology and Kepler-442b Biology.

## 2026-12-23T10:13:00Z | Planning
**Files:** `planning/roadmap.md`
**Description:** Added a Phase 3 note for a `scan` command showing creatures (name only) in adjacent areas/rooms.

## 2026-12-23T10:14:16Z | Fix
**Files:** `src/commands/registry.rs`, `src/help.rs`
**Description:** Set `full_word_only: false` on `consider` so `con <mob>` / `cons <mob>` / `co <mob>` work via standard prefix matching. Updated `HelpTopics::validate()` to check exact command/alias name clashes rather than prefixes (since `cmd_help()` already checks exact topic keywords before commands, keeping `help con` mapped to Constitution).

## 2026-12-23T10:17:17Z | Feature
**Files:** `src/commands/{mod,registry}.rs`, `src/game/{admin,mod}.rs`
**Description:** Added builder/admin `inspect <#mob_id | mob | npc | player>` command (requires `build`) showing full stats for a live creature (from anywhere by `#id`, or by name here: stage, age, mate cooldown, HP, STR/DEX/CON/INT/WIS/CHA with modifiers, COH, combat stats, flags, parents, grudge memory, active target), an NPC here (faction, profession, `teaches`), or an online player (vitals, stats, Eye stats, Insight, roles). Styled per `design/coloring.md`. Verified with `cargo test --lib commands` and `cargo test --lib game::admin`.

## 2026-12-23T10:23:38Z | Docs
**Files:** `design/combat.md`
**Description:** Added a deferred tuning note for `consider_score()` (fold in weapon damage, armor mitigation, mob damage/resistances/immunities, nearby packmates, and coherence/WIS/INT later).

## 2026-12-23T14:44:14Z | Code, Design
**Files:** `src/game/combat.rs`, `design/combat.md`
**Description:** Implemented Phase 2a mob Coherence abilities: `maybe_field_mend` (HP regeneration when `coherence >= 50`, scaling at `>= 75`) and `apply_resonance_pulse` (~25% substitute for physical swings when `attack_type == DamageType::Coherence` or `coherence >= 60`; deals `2..=5 + coh/30` damage, spikes `Exposure` and lowers `Composure` by `Attunement`, partially resisted by `WIS` + `field_sense`). Added unit test and fixed operator precedence on the pulse trigger check. Updated `design/combat.md` with the Phase 2a rules and a note to revisit `consider_score()` buckets.

## 2026-12-23T14:46:47Z | Code
**Files:** `src/game/combat.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `planning/roadmap.md`
**Description:** Added the `scan` command (Info, priority 30) to list living creatures in adjacent areas/rooms by name only, sharing an `adjacent_exits` helper with `pick_escape_exit`. Added a unit test covering empty scans, outdoor-to-outdoor exits, and room-to-area fixture exits.

## 2026-12-23T14:50:15Z | Code
**Files:** `src/game/combat.rs`, `src/game/ecology.rs`, `src/game/admin.rs`, `src/game/mod.rs`, `src/persist.rs`
**Description:** Implemented `INT 10+` mob tool/weapon use. Smart creatures now have a chance to spawn armed with a weapon or `CLEARING_TOOL` (`35%` at `INT 10..=14`, `65%` at `INT >= 15`), scavenge visible weapons/tools from the floor during aggro checks and combat rounds (with a note to extend to corpse contents in Phase 3), gain a weight-based damage bonus (`+1`..`+4`) that also factors into `consider_score` and swing messages, drop wielded items on death, show wielded gear in `consider` and `inspect` (and existing close `examine`), and persist `main_hand` on `SavedMonster`.

## 2026-12-23T14:54:48Z | Planning
**Files:** `planning/roadmap.md`
**Description:** Added a Phase 3 roadmap note for pets and `tame` (`animal_handling` with `WIS`/`CHA`, juvenile imprinting bonus, `INT 10+` companions wielding gear, memory/trust, and coherence resistance).

## 2026-12-23T14:57:56Z | Fix
**Files:** `src/game/combat.rs`
**Description:** `pick_escape_exit` now returns `(Direction, PlayerLocation)` so flee messages name the exit direction (`bolts <dir> and flees!` / `flee <dir>!`) and notify bystanders in both rooms. `check_aggro` now skips mobs already at or below their `flee_threshold` so a hurt fleeing creature doesn't lunge back into combat when a player walks in.

## 2026-12-23T15:00:28Z | Code
**Files:** `src/persist.rs`, `src/game/combat.rs`, `src/game/mod.rs`, `src/bin/rustmud/startup.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`
**Description:** Added persistent creature `Corpse` records and the `skin` command (alias `butcher`, priority 25, `Items`) using the existing `butchery` skill (`DEX`, `WIS`, and `butchery` points). `kill_mob` now leaves a corpse holding rolled loot table items (while wielded weapons still drop immediately to the ground), `mob_lines_at` displays corpses in rooms/areas, and `skin` checks `butchery` per item, trains `butchery`, places recovered items in inventory, and removes the corpse. Added unit test `kill_leaves_corpse_and_skin_harvests_with_butchery`.

## 2026-12-23T15:02:41Z | Code
**Files:** `src/game/admin.rs`
**Description:** Added a `Loot:` line to `inspect` for mobs showing `chance_of_loot%` and each `loot_table` entry's template id, drop percentage, and quantity range.

## 2026-12-23T15:10:46Z | Fix
**Files:** `src/game/combat.rs`
**Description:** Fixed pack-combat retargeting and `flee`: added `next_attacker_here` so `kill_mob` immediately retargets another living attacker in the same room (announcing `You turn to face <name>!`), `tick_combat_with_rng` auto-targets any attacker swinging at an idle player, and `cmd_flee` falls back to `next_attacker_here` so players are never told they are "not fighting anything" while being attacked. Added unit test `killing_one_packmate_retargets_the_next_and_flee_works`.

## 2026-12-23T15:11:55Z | Code
**Files:** `src/game/combat.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`
**Description:** Added the staff `calm` command (`Admin`, `Perm::Build`, priority 25) to stop all fighting for players and creatures in the caller's current location, clear creature grudges so they don't immediately re-aggro, and notify others in the room. Added unit test `calm_requires_build_and_stops_fighting_and_grudges`.

## 2026-12-23T15:16:08Z | Code
**Files:** `src/game/combat.rs`, `src/game/mod.rs`
**Description:** `flee` now works whether or not the player is in combat, costs `FLEE_STAMINA_COST` (5 stamina) per attempt, and refuses when stamina is too low (`You are too exhausted to flee!`). Added passive stamina recovery in `GameState::tick()` (+2 idle / +1 fighting, capped at `max_stamina`) and unit test `flee_works_out_of_combat_and_requires_stamina`.

## 2026-12-23T15:21:52Z | Code
**Files:** `src/mob/player.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/game/combat.rs`, `src/game/movement.rs`
**Description:** Added `Posture` (`Standing`, `Resting`, `Sleeping`) and the `rest`, `sleep`, and `stand` (alias `wake`) commands (`Movement`, priority 25). Updated `GameState::tick()` recovery rates (Standing: +2 SP / +0 HP, fighting +1 SP; Resting: +6 SP / +2 HP / +1.0 Composure; Sleeping: +12 SP / +5 HP / +2.5 Composure). Moving, fleeing, attacking, or taking a hit automatically stands/wakes the player, and `mob_lines_at` shows resting/sleeping posture to others. Added unit test `rest_sleep_and_stand_recover_vitals_on_tick`.

## 2026-12-23T15:23:06Z | Code
**Files:** `src/game/admin.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`
**Description:** Added the staff `heal [player]` command (`Admin`, `Perm::Set`, priority 25) to fully restore HP and stamina to maximum, clear Exposure to 0, and restore Composure to 100 (self if no player is named).

## 2026-12-23T15:27:56Z | Code
**Files:** `src/game/equipment.rs`, `src/game/items.rs`
**Description:** Added dimmed item weights in brackets (`[X kg]` / `[X.Y kg]`) using `carrying.weight_of` and `carrying::kg` to each item line in `equipment` (`eq`) and `inventory` (`i`).

## 2026-12-23T15:30:30Z | Planning
**Files:** `planning/roadmap.md`
**Description:** Added a roadmap note for the `opt` command and player option toggles (`opt` to list, `opt autoloot` for auto `get corpse.*`, `opt autoskin` for auto `skin`, etc.).

## 2026-12-23T15:34:22Z | Fix
**Files:** `src/game/combat.rs`
**Description:** Changed corpse matching in `cmd_skin_with_rng` from exact `"corpse"` / `"body"` checks to prefix matching (`starts_with`) so `skin cor` / `skin bod` match corpses.

## 2026-12-23T15:35:44Z | Fix
**Files:** `src/game/combat.rs`
**Description:** Fixed all three `state.practise()` calls in `combat.rs` (`p_skill_id`, `tactics`, `butchery`) that were discarding their returned skill-gain lines. Combat gains are now pushed to `outbox` and `skin` appends `butchery` gain lines to its output.

## 2026-12-23T15:37:21Z | Code
**Files:** `src/game/training.rs`
**Description:** Changed skill and stat gain messages from `{G}` (green) to `{*}{W}` (bold bright white) and updated the matching unit test assertions.

## 2026-12-23T15:40:49Z | Fix
**Files:** `src/game/comms.rs`, `src/game/ecology.rs`, `src/game/combat.rs`, `src/game/admin.rs`
**Description:** Fixed pre-commit code review findings: (1) made `others_see_a_player_come_and_go` ignore unrelated `mob_gen`/`check_aggro` messages addressed to the mover; (2) passed `zone.coherence` into `MonsterInstance::spawn_with_coherence` in `tick_ecology_with_rng` instead of hardcoding `50`; (3) excluded `Quest` and `Bonded` items from `is_mob_weapon`; (4) added `heal_requires_build_and_restores_vitals` unit test.

## 2026-12-23T16:02:09Z | Code
**Files:** `src/game/prompt.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/bin/rustmud/playing.rs`
**Description:** Added customizable per-player prompts with 7 classic presets (`default`, `minimal`, `full`, `explorer`, `combat`, `brief`, `time`) and dynamic tokens (`%h/%H`, `%s/%S`, `%t`, `%c`, `%e`, `%a`, `%i`, `%p`, `%r`, `%x`, `%T`, `%n`, `%%`). Persisted `prompt: Option<String>` on `CharacterSave`, preserved case in `commands::parse`, added `prompt` command (`Info`, priority 30), and wired `render_prompt` into `playing.rs`. Added unit tests covering vitals, combat target HP%, presets, and custom formats.

## 2026-12-23T16:05:38Z | Docs, Code
**Files:** `src/commands/registry.rs`
**Description:** Expanded `help prompt` to explain every `%` format token (`%h/%H`, `%s/%S`, `%t`, `%c`, `%e`, `%a`, `%i`, `%p`, `%r`, `%x`, `%T`, `%n`, `%%`) within 80 columns.

## 2026-12-23T16:06:39Z | Docs, Code
**Files:** `src/commands/registry.rs`
**Description:** Added `{c}` / `{y}` color tags to presets, `Tokens:`, and every `%` token in `help prompt` (and escaped `{tag}` as `{{tag}`).

## 2026-12-23T16:07:15Z | Code
**Files:** `src/game/prompt.rs`, `src/commands/registry.rs`
**Description:** Added location ID tokens `%z` (zone coords / room breadcrumb zone), `%A` (area id), `%R` (room id), and `%b` (combined breadcrumb `q,r:area` or `room:id`) to prompts, documented them in both `prompt` and `help prompt`, and extended `presets_and_custom_formats_save_and_render` to cover both outdoor and indoor locations.

## 2026-12-23T16:28:49Z | Code
**Files:** `src/game/prompt.rs`
**Description:** Updated the `%b` breadcrumb prompt token to output `q:<q> r:<r> a:<area_id>` outdoors (e.g. `q:0 r:-1 a:1`) and `room:<room_id>` indoors for easy parsing by auto-mappers without GMCP.

## 2026-12-23T16:30:17Z | Code
**Files:** `src/game/prompt.rs`
**Description:** Updated the `explorer` prompt preset to use `[%b] [%x] <%hhp %ssp> ` (`q:<q> r:<r> a:<area_id>` or `room:<room_id>`) so it shows the auto-mapper breadcrumb out of the box.

## 2026-12-23T16:42:36Z | Code
**Files:** `src/game/prompt.rs`
**Description:** Colorized the `%b` breadcrumb prompt token with cyan labels (`{c}q:`, `r:`, `a:`, `room:`) and yellow values (`{y}`).

## 2026-12-23T16:45:06Z | Code, Docs
**Files:** `src/help.rs`
**Description:** Added dynamic `help <skill>` generation for all 58 skills (exact and prefix lookup by id or name), showing description, governing stats, untrained/attunement/crafting flags, related skills, training activities (`skill_activities` plus `study` and `teach`/`learn`), and live NPC trainers pulled directly from `world.npc_templates`. Added unit test `every_skill_has_dynamic_help_within_eighty_columns`.

## 2026-12-23T16:52:24Z | Code, Design
**Files:** `worldgen/render_survey.py`, `worldgen/orbital_survey.png`
**Description:** Created a local Python renderer (`worldgen/render_survey.py`) using Pillow and numpy to generate a 2072x1390 sci-fi orbital geological survey PNG from `worldgen/heightmap.png`, `world_cells.json`, `world_rivers.json`, and `world_summary.json` — featuring hillshaded slate-teal hypsometry, smoothed topographic contours, glowing cyan coastline and vector rivers, subtle scanlines, HUD brackets, elevation legend, compass rose, and Firstfall/Impact Crater reticles.

## 2026-12-23T16:52:55Z | Docs
**Files:** `README.md`
**Description:** Updated `README.md` to reflect recent systems and decisions: combat, mob ecology/lifecycle, smart `INT 10+` weapon use, Coherence abilities, corpses/`skin`, `rest`/`sleep`/`stand`, `blaze` (`CLEARING_TOOL`), `prompt` with presets and mapper breadcrumb tokens, dynamic `help <skill>`, item weights in `eq`/`inventory`, NPC teaching (`teach`/`learn`/`ask <npc> teach`), `roles.json`, all new admin commands, and `worldgen/render_survey.py`.

## 2026-12-23T16:57:25Z | Code, Design
**Files:** `worldgen/render_survey.py`, `worldgen/orbital_survey.png`
**Description:** Rebuilt `worldgen/render_survey.py` to render the orbital geological survey PNG (`2052x1100`) directly from `data/world/map.txt` (exact 1:1 coastline, northern mountain range, western/eastern bays, Impact Crater, and Firstfall right on the water) with organic multi-octave relief shading, smoothed topographic contours, ocean bathymetry, glowing cyan shoreline, and sci-fi HUD framing.

## 2026-12-23T17:00:38Z | Planning, Fix
**Files:** `planning/roadmap.md`, `src/game/prompt.rs`
**Description:** Added a Companion Website roadmap note for an interactive layered orbital survey map over `worldgen/orbital_survey.png`. Escaped the `Current:` line in `cmd_prompt` with `escape_player_text` so literal `{tag}` color codes remain visible when inspecting a saved prompt.

## 2026-12-25T17:19:45Z | Code
**Files:** `src/game/economy.rs`, `src/world/room.rs`, `src/world/loader.rs`, `src/world/mod.rs`, `src/mob/player.rs`, `src/persist.rs`, `src/commands/mod.rs`, `src/commands/registry.rs`, `src/game/mod.rs`, `src/game/stats.rs`, `src/npcs.rs`, `src/game/test_support.rs`, `data/buildings/firstfall.json`
**Description:** Implemented Economy Phase 1 (`design/economy.md`): carried credits stored on stackable `credit_chip` inventory items (`carried_credits`, `add_credits`, `spend_credits`), persistent `bank_balance` on `CharacterSave`, optional `Room.shop` (`Shop` with `buy_markup`, `sell_markdown`, `inventory`, validated in `World::validate()`) and `Room.bank`, and commands `balance`, `deposit`, `withdraw`, `list`, `value`, `buy`, and `sell`. Added `Credits` / `Bank` to `score`, wired Firstfall Sales Floor (room 21) as Corporate Supply shop and Commerce Office (room 24) as a bank, and added unit tests.

## 2026-12-25T17:34:54Z | Code
**Files:** `src/world/room.rs`, `src/world/npc_template.rs`, `src/world/mod.rs`, `src/game/economy.rs`, `data/npcs/hollis.json`, `data/buildings/firstfall.json`
**Description:** Wired `shop: Option<Shop>` onto `NpcTemplate` and added `automated: bool` (default `false`) to `Shop`. Automated room shops (e.g. shipboard kiosks) work unattended; non-automated room shops require an NPC present to make sales. Added `World::validate()` checks for NPC shop inventories. Created Quartermaster Hollis (`data/npcs/hollis.json`, home room 21, referenced by Fatima) and moved the Corporate Supply Depot shop inventory onto him. Added unit test `non_automated_room_shop_requires_npc_and_npc_shop_works`.

## 2026-12-25T18:57:03Z | Fix
**Files:** `data/npcs/hollis.json`, `src/game/economy.rs`
**Description:** Fixed pre-commit code review findings: outfitted Quartermaster Hollis with Corporate Supply depot gear (`security_jacket`, `work_trousers`, `work_boots`, `identity_tags`, `leather_belt`) to satisfy `the_shipped_gear_fills_every_slot_and_dresses_the_cast`, and removed unused `tid` binding in `cmd_sell`.
