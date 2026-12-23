# RustMud — Project Rules & Conventions

## Architecture

See `docs/architecture.md` for the full picture (IPC, sessions, persistence, reboots).

### World Model
- Outdoor world: `World` → `Zone` (one hex cell, keyed by `HexCoord { q, r }`) → `Area` (keyed by `u32` id within its zone)
- Areas link with `AreaRef { zone, area_id }` exits; most areas currently have no area exits
- Buildings: `Room`s with globally unique `u32` ids, loaded from `data/buildings/*.json`
- Area → Room: a gateway object in the area (template with `connects_to_room`, optional `direction`)
- Room → Area: a room exit `ExitDestination::Fixture(FixtureRef { zone, area_id, fixture_id })` naming that gateway
- A player is at `PlayerLocation::Area { zone_q, zone_r, area_id }` or `PlayerLocation::Room { room_id }`
- Directions: 10 (`north`…`southwest`, `up`, `down`); `up`/`down` cannot be walked in outdoor areas
- Objects: `ObjectTemplate`s in a global registry, `ObjectInstance`s on floors, in inventories and in containers
- `World::validate()` runs at load; any error stops startup. Duplicate zone/area/template/fixture ids are load errors

### Mob System
- Shared data: `MobCore` (id, name, health, max_health, location)
- Concrete types: `Player`, `Npc`, `MonsterInstance` — each embeds a `MobCore`
- Trait: `Mobile` — `core()` + `core_mut()` + `describe()` required, the rest default
- Enum: `Mob` — wraps concrete types for mixed collections; implements `Mobile` by delegation
- Monster templates come from data files or from `world/mob_gen.rs`, which generates new creature types
  when players arrive in an area; generated templates are saved in `data/save/state.json`

### Core Subsystems
- **Event core** (`events.rs`): action events with before/after hooks, bounded queue, `presence` and `Talk` listeners, and `eventlog`
- **NPCs** (`npcs.rs`, `world/npc_template.rs`): data-driven NPCs loaded from `data/npcs/`, `talk`/`ask` interactions, and per-character `NpcHistory`
- **Clock & evolution** (`clock.rs`, `world/evolution.rs`): persistent in-game clock and traffic-driven area evolution
- **Creation, stats, skills, appearance & AI** (`creation.rs`, `stats.rs`, `skills.rs`, `appearance.rs`, `describe.rs`, `ai.rs`): multi-step character creation with point-buy stats, personal lockers, and async background LLM calls (Anthropic/OpenAI via `key_env`, daily caps)
- **Client protocol & auth** (`gmcp.rs`, `pager.rs`, `prefs.rs`, `login_guard.rs`): GMCP messaging, NAWS-aware output paging, player preferences, and login throttling

### Module Layout
```
src/
  lib.rs              shared library — declares all modules (imported by both binaries)
  proto.rs            IPC message types: GameMsg (gateway→game), GatewayMsg (game→gateway)
  instance.rs         the private run folder (socket) and the one-copy-only locks
  roles.rs            permissions (fixed), roles (data/world/roles.json), the built-in owner role
  game/               GameState and execute(); one file per topic, each with its own tests
    mod.rs            GameState, execute(), saves, clock, paging, GMCP
    look.rs           look, examine, read, area and room text
    movement.rs       walking, gateways, teleport
    items.rs          get, drop, inventory, stacks, consumables
    containers.rs     put, get from, look in, open and close, lockers, worn packs
    equipment.rs      wield, equip, remove, equipment
    comms.rs          say, yell, whisper, tell, the channels
    ohelp.rs          object template reference (`ohelp`), open to everyone like all help
    stats.rs          score, stat, pointbuy; stats at login and creation
    skills.rs         skills, skill; starting skills at login
    training.rs       skill checks and gains, stat growth, the outdoor exercise listener
    group.rs          groups: invite, accept, leave; last while members are online
    roles.rs          the `role` command: make, change and give out roles
    set.rs            `set <player> <attribute> <value>` for staff
    search.rs         HIDDEN objects: who has found what, and the `search` command
    study.rs          study and Insight: active minutes earn it, study spends it
    teaching.rs       teaching in a group: a teacher beside a student multiplies gains
    admin.rs          builder/admin reports: ofind, mobgen, areainfo, eventlog
    test_support.rs   fixtures shared by the game tests
  persist.rs          accounts, characters, per-player state, world save; atomic writes and backups
  login_guard.rs      login rate-limiting and failure backoff
  creation.rs         character creation flow, professions, personal lockers
  stats.rs            the six stats, point-buy sheet, vitals formulas, Eye stats (`stats.json`)
  skills.rs           the skill list, ranks, values in tenths, directions, name matching, training rules (`skills.json`)
  help.rs             help topics that are not commands (stats, vitals, Attunement, ...) (`help.json`)
  appearance.rs       character appearance sheets and formatting
  describe.rs         player `describe` command and AI description proposals
  ai.rs               async LLM provider client (Anthropic/OpenAI), config, daily caps
  events.rs           event core, listeners (presence, talk), eventlog
  npcs.rs             NPC state, dialogue (`talk`/`ask`), per-player NPC history
  clock.rs            in-game clock and time formatting
  gmcp.rs             GMCP payload builders and routing
  pager.rs            NAWS-aware terminal output paging
  prefs.rs            per-player preferences (`pref`)
  names.rs            name matching and disambiguation helpers
  color.rs            {tag} colour codes → ANSI; escape_player_text() for player-typed text
  telnet.rs           LineDecoder: strips telnet negotiation, NAWS/GMCP framing, caps line length
  faction.rs          Faction enum
  bin/
    gateway.rs        durable connection manager — holds all TCP clients
    schema.rs         prints JSON Schema for zone files, or `help.json` with `help`
    rustmud/          the game server binary; main.rs only starts it
      main.rs         load_game(), then run()
      startup.rs      loads the world, settings, save file and clock
      server.rs       gateway connection loop, message handling, Signal
      session.rs      SessionState and input dispatch
      login.rs        username, password, new account
      auth.rs         password checks on blocking threads
      characters.rs   character menu: select, create, delete, enter the game
      playing.rs      in-game input; shutdown and reboot
      restore.rs      puts a saved character back into the world
      saves.rs        world and player saves
      wire.rs         sending to the gateway
      ai_runner.rs    starts queued AI requests
  commands/
    mod.rs            Command enum, ParseError, parse(), help_text()
    registry.rs       CommandDef, Registry, prefix matching
  world/
    mod.rs            World, find_gateway(), validate(), re-exports
    hex.rs            HexCoord, AreaRef, FixtureRef, ExitDestination, PlayerLocation
    zone.rs           Zone
    area.rs           Area (objects, spawns, visit counters)
    room.rs           Direction (+ FromStr), Room
    object.rs         ObjectTemplate, ObjectInstance, categories, flags, 12 equip slots
    npc_template.rs   NpcTemplate, Topic, Persona: the data/npcs file format
    mob_template.rs   MonsterTemplate, MobRegistry
    mob_gen.rs        procedural creature generation
    evolution.rs      traffic-driven area evolution stages
    worldmap.rs       ASCII world map (wmap)
    loader.rs         load_world(), LoadError, ZoneFile/AreaFile/BuildingFile/RoomFile
  mob/
    mod.rs            Mobile trait, Mob enum, re-exports
    core.rs, player.rs, npc.rs, monster.rs

data/
  zones/              outdoor zones, one JSON file each (NNN_slug.json)
  buildings/          building interiors (room clusters)
  objects/            shared object templates (clothing, weapons, accessories)
  npcs/               NPC definitions, one JSON file per NPC
  world/              world map (`map.txt`) and global configs (`ai.json`, `clock.json`, `creation.json`, `stats.json`, `skills.json`, `help.json`, `roles.json`)
  state/              runtime: last_room_id, players/<id>.json (+ .bak)
  accounts/, characters/, save/, wiped/   runtime, gitignored

tools/
  mudplay/            MCP server that lets an agent play the game (held-open telnet sessions,
                      GMCP state); registered in .mcp.json; tests: python3 -m unittest discover tools/mudplay
```

### Networking Architecture
Two separate binaries communicate over a Unix domain socket at `data/run/rustmud.sock` (a folder only the server's user can open; both binaries run from the repo root). Each takes a lock in `data/run/` at start, so a second copy of either refuses to run:

- **`gateway`** (port 4000) — durable; holds all player TCP connections. When the game is down it tells players to wait.
- **`rustmud`** (game loop) — connects TO the gateway (not the other way). Can be freely killed and restarted. Players stay connected through a reboot.

**Start order**: start `gateway` first, then `rustmud`. The game retries the Unix socket connection automatically.

**IPC protocol**: newline-delimited JSON. Messages are tagged with `"type"`:
- Gateway → Game (`GameMsg`): `connect`, `input`, `disconnect`, `window_size`, `gmcp_ready`, `gmcp`
- Game → Gateway (`GatewayMsg`): `output`, `gmcp`, `broadcast`, `disconnect`, `authenticated`, `disconnect_all`, `shutdown`

**Reboot procedure**: `reboot` in game (Dev), or stop `rustmud` with Ctrl+C / SIGTERM and start it again. Players see `[Game is rebooting. Please wait...]` and are restored when the game reconnects.

**`GameState`**: holds `players: HashMap<u32, Player>` keyed by `client_id`. `execute()` takes a `client_id` and returns `(String, bool)` — the output text and whether the player should stay connected.

### Schema Tool
- Run `cargo run --bin schema` to print JSON Schema for zone files (`ZoneFile`), or `cargo run --bin schema help` for `data/world/help.json` (`HelpTopics`); building files have no schema output yet
- Pipe to a file: `cargo run --bin schema > schema/zone.json`
- When adding a new data file format: derive `JsonSchema` on its file structs, add `schema_for!(...)` to `src/bin/schema.rs`
- Data file structs must be `pub` in their module to be reachable from the schema binary
- `#[serde(default)]` on optional fields correctly marks them non-required in the schema

### Data Files
- Zone files live in `data/zones/`, named `NNN_slug.json` — numeric prefix controls load order
- Zone format: `{ q, r, name, description, biome_origin?, coherence?, radius_steps?, areas: [...], object_templates?, mob_templates? }`
- Area format: `{ id, name, description, exits?: { "north": { zone: { q, r }, area_id } }, fixtures?, objects?, mobs? }`
- Building files live in `data/buildings/`: `{ id, name, breadcrumb_zone, breadcrumb_building, rooms: [...], object_templates?, mob_templates? }`
- Object files live in `data/objects/`: `{ object_templates: [...] }`, for gear that belongs to no one place (clothing, jewellery, packs, weapons)
- NPC files live in `data/npcs/`, one per NPC (see `design/npcs.md`)
- Equip slots: `off_hand`, `head`, `neck`, `torso` (`body` still accepted), `back`, `waist`, `hands`, `ring` (two ring fingers), `legs`, `feet`; weapons go in the main hand
- Room exits: `{ "type": "room", "room_id": N }` or `{ "type": "fixture", "zone": { q, r }, "area_id": N, "fixture_id": "..." }`
- Direction keys are lowercase: `"north"`, `"northeast"`, …, `"up"`, `"down"`

### Command System
- Commands are defined in `src/commands/registry.rs` as `CommandDef` structs registered in `Registry::build()`
- `CommandDef` fields: `name`, `priority: u32`, `aliases`, `full_word_only`, `category`, `usage`, `description`, `parse`
- **Priority convention**: lower number = higher priority (1 beats 2). Used only to break ties when multiple command names share a prefix.
- **Prefix matching**: users can abbreviate any command to any unambiguous prefix — no explicit abbreviation aliases needed.
  - `l` → `look`, `n` → `north`, `r` → `read`, `o` → `ooc`
  - When a prefix matches multiple commands, the lowest-priority-number wins.
  - If the best two matches share the same `priority`, `ParseError::AmbiguousCommand` is returned.
  - `full_word_only: true` (`shutdown`, `reboot`) excludes a command from prefix matching entirely.
- **Alias rules**: only use `aliases` for things that can't be expressed as name prefixes:
  - Special characters: `"?"` → `help`
  - Full alternative words: `"exit"` → `quit`, `"take"` → `get`, `"goto"` → `teleport`
  - Never put single-letter abbreviations in `aliases` — let prefix matching handle them.
- **Case**: arguments are lowercased before parsing, except for `Communication` commands, which keep the player's text.
- **Player text**: anything a player typed that is shown to others goes through `escape_player_text()`.
- **Categories** (`Category` enum in `registry.rs`): `Movement`, `Items`, `Info`, `Communication`, `Admin` — drives the help system.
- Lookup order in `Registry::find()`: exact name → exact alias → prefix-sorted-by-priority.
- Admin commands are permission-checked: reports that only read `GameState` (`ofind`, `mobgen`, `areainfo`, `eventlog`) in `src/game/admin.rs`; commands that control the server process (`shutdown`, `reboot`) in `on_command()` in `src/bin/rustmud/playing.rs`.

## Rust Conventions
- Private fields, public methods — callers use the API, never raw HashMap access
- `pub use` re-exports in `mod.rs` — flatten the public API; internal structure is an impl detail
- `impl Into<String>` for string params in constructors — accept `&str` or `String` without coercion at callsite
- `#[derive(Debug)]` on all data types
- `Copy` on small, heap-free structs (e.g. `HexCoord`, `AreaRef`, `PlayerLocation`)
- Follow `design/coloring.md` for `{tag}` colors and separators in UI, lists, and help output (never in static room/area prose descriptions)

## Testing Rules
- All pure logic must be tested: parsers, lookups, calculations, data integrity
- Skip testing: I/O, `describe()` / output formatting (fragile, breaks on wording changes)
- World integrity: always test via `World::validate()` — catches dead exit references
- Tests live in `#[cfg(test)] mod tests` at the bottom of the relevant source file
- Use `assert!(matches!(...))` for enum variant matching
- Test helper functions (e.g. `make_world()`, `loc()`) live inside the `tests` module; helpers shared by the test modules of several files in one folder go in that folder's `#[cfg(test)] mod test_support` (`src/game/test_support.rs`, `src/bin/rustmud/test_support.rs`)

## Agent Actions Log
- Every piece of work an agent does gets an entry in `agent_actions/log.md`, appended at the bottom
- Use the format and categories at the top of that file: `## <UTC ISO time> | Category`, then `**Files:**` and `**Description:**`; get the time with `date -u +%Y-%m-%dT%H:%M:%SZ`
- Write the entry before committing and include it in the same commit as the work it describes
