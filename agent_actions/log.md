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
