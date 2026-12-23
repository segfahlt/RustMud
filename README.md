# RustMud

A science-fiction MUD set on **Kepler-442b ("The Eye")** — an alien world where humanity's first interstellar colony is struggling to survive. Written in Rust with a focus on a clean, extensible engine that can support a full persistent world with real game depth.

## Setting

The colony ship *Perihelion* made landfall at the site now called **Firstfall**. Players wake from cryosleep into a world where corporate authority, alien coherence fields, and the demands of survival shape every interaction. The world is divided between outdoor hex zones — each with its own biome, evolution stage, and alien coherence level — and building interiors accessed through fixture gateways.

## Architecture

RustMud runs as two separate binaries:

- **Gateway** (`src/bin/gateway.rs`) — holds all player TCP connections. Never needs to restart. Survives game reboots without dropping sockets.
- **Game** (`src/bin/rustmud/`) — runs the world, session state machine, and command logic. Communicates with the gateway over a Unix domain socket using newline-delimited JSON.

This split means the game can be rebooted for code changes or world reloads while players stay connected — no re-login required, no dropped connections.

## World Model

### Outdoor zones (hex grid)
The overworld uses a hex coordinate system. Each **zone** (one hex cell) contains one or more **areas** that players move between. Zones have a biome origin, coherence level, and evolution stage that drive ambient descriptions and alien effects.

### Building interiors (room networks)
Buildings are networks of **rooms** loaded from separate JSON files. Fixture objects in areas act as gateways — entering them moves the player into the room cluster. Rooms connect to each other and back to area fixtures via directional exits.

### World continuity & live systems
- **Persistence:** Floor objects, per-player state, live creatures, unskinned corpses, blazed wilderness areas, generated mob templates, area evolution, and the in-game clock persist across reboots with atomic writes and backups.
- **Character creation & appearance:** Guided creation with appearance sheets, professions, point-buy stats, personal Earth items, personal lockers, and optional AI-assisted character descriptions (`describe`).
- **Skills, teaching & study:** 58 open skills with no world locks, trained through active play, `study` (Insight + data chips/archive), player `teach`, and NPC `learn` (`ask <npc> teach`). Every skill has a dynamic `help <skill>` page generated from `skills.json` and NPC templates.
- **Wilderness blazing:** `blaze <dir>` requires a `CLEARING_TOOL` and triggers an async AI area description with timed clearing beats, persisting forged trails in `data/save/state.json`.
- **Mob ecology & combat:** Region-based spawn pools (`carrying_capacity`, wildness-weighted placement), lifecycle stages (`Juvenile` → `Adult` → `Elder`) and mating on active server time, classic 2-second auto-attack combat (`kill`, `flee`, `consider`, `scan`), unified 6-stat mob rolls with rare `INT 10+` breakouts (smart aggro, floor/spawn weapon use, weapon drops), mob Coherence abilities (`Resonance Pulse`, `Field Mend`), persistent corpses with `skin`/`butcher` (`butchery` skill), and `rest`/`sleep`/`stand` recovery.
- **NPCs & events:** Data-driven NPCs (`talk` / `ask`) with per-player memory and built-in `ask <npc> teach`, backed by an action event core (`presence` and `Talk` listeners, `eventlog`, login/logout alerts for `Perm::Events`).
- **Client support:** Telnet NAWS window-size negotiation, output paging (`pref`), customizable `prompt` with 7 classic presets and auto-mapper location tokens (`%b`, `%z`, `%A`, `%R`), colorized help, item weights in `eq`/`inventory`, and GMCP (`Room.Info`, `Char.Items`, etc.).

## Object System

Objects are defined as **templates** (blueprints in JSON data files) and instantiated as **instances** at runtime. The object registry holds all templates; instances carry per-copy state.

### Categories

| Category | Description |
|----------|-------------|
| `weapon` | Wieldable in main or off hand |
| `armor` | Worn in a body slot |
| `tool` | Utility item |
| `consumable` | Eaten, drunk, or used — restores health or triggers effects |
| `component` | Crafting material, typically stackable |
| `container` | Carried storage with a slot capacity |
| `data` | Books, notes, data chips — readable |
| `currency` | Stackable credits and trade tokens |
| `trade_good` | Barter items |
| `quest` | Key story items — cannot be dropped or sold |
| `bonded` | Soul-bound to the first character who picks them up |
| `structural` | Walls, gates, doors |
| `crafting_station` | Forges, workbenches, terminals |
| `environmental` | Plants, terrain features, ambient scenery |
| `toggle` | Switches, levers, control panels |
| `commerce` | Vendor terminals |
| `coherence` | Alien growths and coherence emitters |

### Flags

`STACKABLE` · `NO_DROP` · `NO_SELL` · `NO_GIVE` · `NO_TRADE` · `BONDED` · `TWO_HANDED` · `LIGHT_SOURCE` · `PERISHABLE` · `RESTRICTED` · `HIDDEN` · `QUEST` · `PERSONAL` · `CLOSEABLE` · `CLEARING_TOOL` · `EARTH_ORIGIN` · `CORPORATE_ISSUE` · `SETTLER_MADE` · `ALIEN_MADE` · `SALVAGED`

### Equipment slots

`main_hand` · `off_hand` · `head` · `neck` · `torso` (`body` accepted) · `back` · `waist` · `hands` · `ring` (either ring finger, two rings at once; `ring_right` names the right one) · `legs` · `feet`

### Item behaviours

- **Stacking** — stackable items merge automatically on pickup and split on drop; quantity is shown in inventory
- **Containers** — items can be put into and retrieved from carried bags and cases
- **Bonded items** — bind to the first character who picks them up; no other character can take them
- **Quest / NoDrop** — cannot be dropped, either directly or inside a container

## Commands

### Movement, exploration & combat
`north` (`n`) · `south` (`s`) · `east` (`e`) · `west` (`w`) · `up` (`u`) · `down` (`d`) · `ne` · `nw` · `se` · `sw`
`look` · `look <dir>` · `examine <thing>` · `go <dir>` · `enter <dir>` · `blaze <dir>` · `search` · `scan` · `wmap`
`kill <target>` (`attack`) · `flee [dir]` (works out of combat; costs stamina) · `consider <target>` · `rest` · `sleep` · `stand` (`wake`)

### Items & corpses
`get <item>` · `drop <item>` · `get <n> <item>` · `drop <n> <item>`
`put <item> in <container>` · `get <item> from <container>` · `look in <container>`
`open <container>` · `close <container>` · `skin [corpse]` (`butcher`)
`read <item>` · `eat <item>` · `drink <item>` · `use <item>`

### Equipment
`wield <weapon>` · `equip <item>` (alias `wear`) · `remove <item>` (aliases `unwield`, `unequip`) · `equipment` (`eq`) · `inventory` (`i`, `inv`) — both show item weights in `[kg]`

### Communication, groups & NPCs
`say <msg>` · `yell <msg>` (`shout`) · `whisper <player> <msg>` · `tell <player> <msg>` · `gossip <msg>` · `ooc <msg>` · `faction <msg>`
`group [invite <player>|accept|leave]` · `teach [<player> <skill>|accept|stop]` · `learn [<skill> from <teacher> [insight]]`
`talk [to] <npc> [text]` · `ask <npc> [about] <topic>` · `ask <npc> self` · `ask <npc> teach`

### Information & Session
`help` · `help <command|topic|skill>` · `ohelp` · `ohelp -list` · `ohelp <name>` · `ohelp -desc <text>`
`score` · `stat <name> raise|lower|lock` · `pointbuy` · `skills [all|<group>|<era>]` · `skill <name> raise|lower|lock` · `study`
`time` · `describe` · `pref` · `prompt [<preset|format>]` · `password <current> <new>` · `quit` (`exit`)

### Admin / Builder
`ofind <template_id>` · `osearch <query|-flag|-cat|-mat|-slot>` · `give [<player>] <template_id> [count]`
`moblist [here|<q> <r>]` · `mobtemplates` (`mobt`) · `inspect <#mob_id|mob|npc|player>` · `calm` · `heal [player]`
`players` · `role [...]` · `set <player> <attr> <value>` · `delchar <player> [confirm]` · `set_password <account> <password>`
`teleport <room_id>` · `teleport <q> <r> <area_id>` · `mobgen` · `areainfo` · `eventlog`
`shutdown` · `reboot` · `reboot refresh`

## Building and Running

### Build

```bash
cargo build
```

### Start the gateway

```bash
cargo run --bin gateway
```

### Start the game (second terminal)

```bash
cargo run
```

### Connect (third terminal)

```bash
telnet localhost 4000
```

Type `help` for available commands.

## Data Layout

```
data/
  zones/           # Outdoor hex world — committed to git
  buildings/       # Interior room clusters — committed to git
  objects/         # Shared object templates (clothing, weapons, accessories) — committed to git
  npcs/            # NPC definitions — committed to git
  world/           # World map (`map.txt`) and global config (`ai.json`, `clock.json`, `creation.json`, `stats.json`, `skills.json`, `help.json`, `roles.json`)
  state/           # Runtime — room ID sequence; players/ holds per-player save files (gitignored)
  accounts/        # Runtime — gitignored
  characters/      # Runtime — gitignored
  wiped/           # Accounts archived by hand before a wipe (gitignored; the game never writes here)
  save/            # Runtime — gitignored (world state)
    state.json
```

Zone and building files follow the schema printed by:

```bash
cargo run --bin schema
```

## Roles & Permissions

Roles and permissions live on the character file and are defined in `data/world/roles.json` (managed in-game with `role`). One account can have both staff and regular player characters.

The built-in **owner** role (automatically granted to the first character created on a fresh server) satisfies every permission check. See `design/roles.md` for the full permission list (`build`, `set`, `teleport`, `events`, `roles`, `see_hidden`, `reboot`, `shutdown`, etc.).

## World Map Rendering

To regenerate the sci-fi orbital geological survey PNG (`worldgen/orbital_survey.png`) from `worldgen/` assets (`heightmap.png`, `world_cells.json`, `world_rivers.json`, `world_summary.json`):

```bash
worldgen/bin/python3 worldgen/render_survey.py
```

## Running Tests

```bash
cargo test
```

All tests are inline — parse tests cover every command variant, behaviour tests exercise commands through the full `execute()` path.
