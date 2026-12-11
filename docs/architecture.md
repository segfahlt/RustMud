# RustMud Architecture

## Overview

RustMud is split into two long-running binaries that communicate over a Unix domain socket using newline-delimited JSON.

```
Players (TCP)
    │
    ▼
┌─────────────────────────────────────────────┐
│  Gateway  (src/bin/gateway.rs)              │
│  - Holds all TCP sockets                    │
│  - Stores character_id per connection       │
│  - Survives game reboots                    │
└───────────────┬─────────────────────────────┘
                │ Unix socket (data/run/rustmud.sock)
                │ Newline-delimited JSON (GameMsg / GatewayMsg)
                ▼
┌─────────────────────────────────────────────┐
│  Game Loop  (src/bin/rustmud/)              │
│  - Session state machine per client         │
│  - World model + command execution          │
│  - Saves state on shutdown/reboot           │
└─────────────────────────────────────────────┘
```

The gateway is the durable half. The game loop can be killed and restarted freely — when it reconnects, the gateway re-announces every connected client (with their stored `character_id`), and the game restores their session without prompting.

---

## IPC Protocol (`src/proto.rs`)

### Game → Gateway (`GatewayMsg`)

| Variant | Fields | Effect |
|---------|--------|--------|
| `Output` | `client_id`, `text` | Send text to one client |
| `Gmcp` | `client_id`, `message`, `data` | Send a GMCP payload (dropped if client hasn't subscribed to that package) |
| `Broadcast` | `text` | Send text to all clients |
| `Disconnect` | `client_id` | Close one client's TCP socket |
| `Authenticated` | `client_id`, `character_id` | Gateway stores character_id for this socket |
| `DisconnectAll` | `message` | Broadcast message, close all sockets, clear map |
| `Shutdown` | — | Disconnect all, `process::exit(0)` in gateway |

### Gateway → Game (`GameMsg`)

| Variant | Fields | When |
|---------|--------|------|
| `Connect` | `client_id`, `addr`, `character_id?` | New TCP connection, or re-announce on game reconnect |
| `Input` | `client_id`, `line` | A line of text from a player |
| `Disconnect` | `client_id` | Player's TCP socket closed |
| `WindowSize` | `client_id`, `width`, `height` | Client reported or resized its terminal window (telnet NAWS) |
| `GmcpReady` | `client_id` | Client enabled GMCP; game pushes initial room/inventory state |
| `Gmcp` | `client_id`, `message`, `data` | Client sent a GMCP request (e.g. `Char.Items.Inv`) |

---

## Session State Machine (`src/bin/rustmud/session.rs`)

Each connected client has a `SessionState` entry in a `HashMap<u32, SessionState>`.

```
NeedUsername
    │ valid username
    ├── account exists ──► NeedPassword ──► (Authenticating) ──► CharacterSelect
    └── new account   ──► NeedNewPassword ──► (Authenticating) ──► NeedPasswordConfirm ──► (Authenticating) ──► CharacterSelect
                                                                                                                   │
                                                                 N (new char) ──► NeedCharName ──► Creating ──────► Playing
                                                                 D (delete)   ──► DeleteWhich ──► DeleteConfirm ──► CharacterSelect
                                                                 1..n (pick)  ────────────────────────────────────► Playing
```

- Password hashing and checking (argon2id) run on blocking threads, limited to one job per CPU. While a job runs
  the session is `Authenticating { ticket }` and input is ignored; the result is only applied if its ticket matches.
- Three wrong passwords on one connection disconnect it.
- Logging in to a character that is already online takes over the existing session (live inventory and position
  move to the new connection) instead of loading a second copy from disk.

`SessionState::Playing` carries `{ account_id, character_id }`. A player's roles are loaded from the character file at login onto the `Player`; permission checks go through `GameState::can(client_id, Perm)`, which reads the current roles, so role changes take effect at once (`design/roles.md`).

On `GameMsg::Connect { character_id: Some(id) }` (reboot reconnect), the game skips straight to `Playing` by calling `restore_character()`.

---

## Persistence

All writes are atomic: write a temp file, fsync, rename over the target, fsync the directory.

### Runtime files (gitignored)

| Path | Content | Written |
|------|---------|---------|
| `data/accounts/<username>.json` | Account: username, password_hash (argon2id), character list | on sign-up / new character / delete |
| `data/characters/<id>.json` | Character: id, account_id, display name, home_location, roles (older files' permissions are converted on load), faction, profession, appearance | on creation |
| `data/state/players/<id>.json` | Player state: location, health, inventory, equipment, page prefs, locker, description, description_facts (creation facts waiting for a first description), description_tries (first descriptions asked for from them), npc_history, stats, skills, study (Insight banked and active minutes toward the next), taught (points teachers added to each skill today) | on quit, disconnect, autosave, shutdown |
| `data/world/roles.json` | Roles and their permissions, committed like the other world files; the owner role is built in and not stored here. The starting roles (admin, dev, builder) are used when it is missing | on every `role` change |
| `data/state/players/<id>.json.bak` | The previous good version of the player file | whenever the player file changes |
| `data/save/state.json` | World state: floor objects in areas and rooms, generated mob templates, area evolution, game clock | autosave, shutdown, reboot |
| `data/save/state.json.bak` | Copy of the world save taken at startup | startup |
| `data/state/last_room_id` | Room id sequence for rooms created at runtime | autosave, shutdown, reboot |
| `data/wiped/` | Accounts archived by hand before a wipe; deleting a character in the game removes its files instead | never by the game |

### Static data (committed)

| Path | Content |
|------|---------|
| `data/zones/*.json` | Outdoor zones: areas, gateways, object and mob templates |
| `data/buildings/*.json` | Building interiors: rooms, exits, object and mob templates |
| `data/objects/*.json` | Shared object templates (clothing, weapons, accessories, study terminals and datapads) |
| `data/npcs/*.json` | Data-driven NPC definitions, greetings, topics, and personas |
| `data/world/map.txt` | World map shown by `wmap` |
| `data/world/ai.json` | AI provider and per-use configuration (`key_env`, caps, models) |
| `data/world/clock.json` | Game clock settings and time-of-day phases |
| `data/world/creation.json` | Character creation professions, kits, and Earth items |
| `data/world/skills.json` | Every skill (era, group, stats, description, untrained use, Attunement needed), ranks, groups, eras, the cap, profession starting skills |
| `data/world/help.json` | Help topics that are not commands: name, keywords, text with `{placeholders}` filled from `stats.json` and `skills.json`, the stat whose skills are listed, see also. Checked at startup: no keyword may hide a command's help |
| `data/world/stats.json` | Point-buy costs and budget, profession stat bonuses and suggested spreads, vitals formulas, caps, attunement stages |

### Key invariants

- Character ID = `name.to_lowercase()`. Globally unique. Stable across reboots.
- Permissions live on the character file, not the account. One account can hold an admin character and a regular player character for testing.
- A quit or disconnect saves only that player's file. Everything is saved every 60 s (autosave) and on shutdown, reboot, Ctrl+C and SIGTERM. A crash can lose up to 60 s of world changes.
- An unchanged player record is not rewritten, so the `.bak` is always one real change old.
- If a player file is damaged, login restores from `.bak`, moves the damaged file aside as `.corrupt-<time>`, and tells the player. If both are unreadable the login is refused; a character is never silently restarted.
- The game refuses to start if `state.json` exists but cannot be read.
- Legacy saves that kept player state inside `state.json` are migrated to per-player files at startup.

---

## Module Layout

```
src/
  lib.rs              — pub mod declarations
  proto.rs            — GameMsg / GatewayMsg IPC types
  instance.rs         — the private run folder (socket) and the one-copy-only locks
  persist.rs          — all file I/O: accounts, characters, player state, world save
  roles.rs            — permissions (fixed), roles (data/world/roles.json), the built-in owner role
  game/               — GameState and execute(); one file per topic, each with its own tests
    mod.rs            — GameState, execute(), saves, clock, paging, GMCP, mob generation trigger
    look.rs           — look, examine, read, area and room text
    movement.rs       — walking, gateways, teleport
    items.rs          — get, drop, inventory, stacks, consumables
    containers.rs     — put, get from, look in, open and close, lockers, worn packs
    equipment.rs      — wield, equip, remove, equipment
    comms.rs          — say, yell, whisper, tell, the channels
    ohelp.rs          — object template reference (`ohelp`), open to everyone like all help
    stats.rs          — score, stat, pointbuy; stats at login and creation
    skills.rs         — skills, skill; starting skills at login
    training.rs       — skill checks and gains, stat growth, the outdoor exercise listener
    group.rs          — groups: invite, accept, leave; last while members are online
    roles.rs          — the `role` command: make, change and give out roles
    set.rs            — `set <player> <attribute> <value>` for staff
    search.rs         — HIDDEN objects: who has found what, and the `search` command
    study.rs          — study and Insight: active minutes earn it, study spends it
    teaching.rs       — teaching in a group: a teacher beside a student multiplies gains
    admin.rs          — builder/admin reports: ofind, mobgen, areainfo, eventlog
  color.rs            — {tag} colour codes, escape_player_text()
  telnet.rs           — LineDecoder: strips telnet negotiation, NAWS/GMCP framing, handles backspace, caps line length
  gmcp.rs             — GMCP payload builders and routing
  pager.rs            — NAWS-aware output paging
  prefs.rs            — per-player preferences (`pref`)
  names.rs            — name matching and disambiguation helpers
  faction.rs          — Faction
  clock.rs            — in-game clock and time-of-day phases
  events.rs           — action event core, presence & talk listeners, eventlog; the exercise listener is in game/training.rs
  npcs.rs             — NPC dialogue (`talk`/`ask`) and per-character NPC history
  creation.rs         — character creation flow, professions, personal lockers
  stats.rs            — the six stats, point-buy sheet, vitals formulas, Eye stats
  carrying.rs         — weight and volume: load, carry limit, what fits in a container
  skills.rs           — the skill list, ranks, values in tenths, directions, name matching, training rules
  appearance.rs       — character appearance sheets and formatting
  describe.rs         — `describe` command and AI description proposals
  ai.rs               — async LLM provider client (Anthropic/OpenAI), daily caps
  login_guard.rs      — login rate-limiting and failure backoff
  commands/
    mod.rs            — Command enum, parse(), help_text()
    registry.rs       — CommandDef, Registry, priority-based prefix matching
  world/
    mod.rs            — World (zones, rooms, registries), find_gateway(), validate()
    hex.rs            — HexCoord, AreaRef, FixtureRef, ExitDestination, PlayerLocation
    zone.rs, area.rs  — Zone, Area
    room.rs           — Room, Direction
    object.rs         — ObjectTemplate, ObjectInstance, categories, flags, 12 equip slots
    npc_template.rs   — NpcTemplate and NPC data loader structs
    mob_template.rs   — MonsterTemplate
    mob_gen.rs        — procedural creature generation
    evolution.rs      — traffic-driven area evolution
    worldmap.rs       — world map
    loader.rs         — load zones, buildings, objects, and NPCs; duplicate checks
  mob/
    mod.rs            — Mobile trait, Mob enum
    core.rs           — MobCore: id, name, location, health
    player.rs         — Player: MobCore + character_id, inventory, equipment
    npc.rs, monster.rs
  bin/
    gateway.rs        — Durable TCP+Unix gateway
    schema.rs         — Prints JSON Schema for zone files
    rustmud/          — the game server; main.rs only starts it
      main.rs         — load_game(), then run()
      startup.rs      — loads the world, settings, save file and clock
      server.rs       — gateway connection loop, message handling, Signal
      session.rs      — SessionState and input dispatch
      login.rs        — username, password, new account
      auth.rs         — password checks on blocking threads
      characters.rs   — character menu: select, create, delete, enter the game
      playing.rs      — in-game input; shutdown and reboot
      restore.rs      — puts a saved character back into the world
      saves.rs        — world and player saves
      wire.rs         — sending to the gateway
      ai_runner.rs    — starts queued AI requests
```

### Gateway protections

- Each client has its own writer task with a bounded queue; a client that stops reading is dropped
  instead of stalling everyone else.
- Writes to the game go through a dedicated task, so a burst of input cannot deadlock the gateway and the game.
- Input is limited per client (64 queued lines); excess input gets one `[Server busy: input dropped.]` notice per burst.
- Lines are capped at 1 KB and telnet negotiation bytes are removed before they reach the game.

---

## Reboot Mechanics

There is no process supervisor in the repo: after `reboot` or `reboot refresh` the game process exits and must be
started again (by hand or by whatever runs it). The gateway keeps players connected meanwhile.

| Event | What happens |
|-------|-------------|
| `Ctrl+C` / SIGTERM on game | Save everyone at their current position, game exits, gateway waits for it to return |
| `reboot` command (Dev) | Same save, game exits; on restart the gateway re-announces clients and sessions are restored |
| `reboot refresh` (Admin) | Save everyone at their home location, gateway sends `DisconnectAll`, game exits |
| `shutdown` command (Admin) | Save, gateway receives `Shutdown` → disconnects all → gateway exits |

`shutdown` and `reboot` must be typed in full; they are never matched by abbreviation.

---

## Adding Features: Key Extension Points

- **New command** → `src/commands/registry.rs` (new `CommandDef`) + `src/commands/mod.rs` (new `Command` variant) + `src/game/mod.rs` (`execute()` match arm) + the handler and its tests in the `src/game/` file for its topic
- **New world data** → `src/world/` structs + loader file structs + checks in `World::validate()`
- **New character data** → `CharacterFile` (rarely changes) or `CharacterSave` (changes in play) in `persist.rs`, with `#[serde(default)]` so old files still load
- **New IPC message** → `proto.rs` + handler in gateway.rs `Event::GameMsg` match + sender in `src/bin/rustmud/`
- **New permission** → `Perm` in `roles.rs` (name and description) + check with `state.can(client_id, Perm::X)` at the call site; add it to the starting roles if they should have it
