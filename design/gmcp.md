# GMCP

GMCP (telnet option 201) carries structured data beside the game text: maps,
status bars, inventory panes and chat windows in clients such as Mudlet and
Smudgy. There is no single standard. The Iron Realms reference is the one most
clients follow, Aardwolf's is the other common one, and Mudlet adds its own
`Client.*` and `External.*` packages. RustMud follows Iron Realms names and
shapes, and adds Aardwolf's spelling where Smudgy reads it.

Sources (read 2026-12-06):
- Iron Realms: https://nexus.ironrealms.com/GMCP
- Aardwolf: https://www.aardwolf.com/wiki/index.php/Clients/GMCP
- Nick Gammon: https://www.gammon.com.au/gmcp
- Mudlet Discord: https://wiki.mudlet.org/w/Standards:Discord_GMCP
- Smudgy source (auto-mapper `engine.ts`, GMCP typings `smudgy-core.d.ts`)

## How it works

- The gateway offers `IAC WILL GMCP` on connect. A client that answers `DO`
  then sends `Core.Hello` and `Core.Supports.Set`.
- The gateway keeps each client's supported packages (`Core.Supports.Set`,
  `.Add`, `.Remove`) and drops any outgoing message the client did not ask for.
  `Char` covers `Char.Vitals`, `Char.Items` and so on. `Core.*` always passes.
- The gateway answers `Core.Ping` itself, logs `Core.Hello`, ignores
  `Core.KeepAlive`, and sends `Core.Goodbye` before it closes a connection.
  Every other client message goes to the game.
- The game keeps, per client, a view of what it last sent. After every
  command, login and clock tick it compares that view with the game state and
  sends only what changed. Nothing a command does has to report itself, so
  pickups, drops, moves, teleports and creatures wandering in are all covered.
- When a client adds packages the gateway tells the game (`GmcpReady`), which
  forgets that client's view so the whole picture goes out again. The game
  builds nothing for clients that never asked for GMCP. If the input caps
  refuse a `GmcpReady`, the gateway sends it with the client's next input. When
  the game restarts, the gateway re-announces every GMCP client.
- GMCP never shows more than the text game does: no other player's faction,
  and no contents of a container the player could not `look in`.

## Server to client

| Message | When | Data |
|---|---|---|
| `Char.Name` | Login | `{ name, fullname }` |
| `Char.StatusVars` | Login | `{ name, profession, faction, str, dex, con, int, wis, cha }` with captions |
| `Char.Status` | Login in full, then changed keys only | `{ name, profession, faction, str, dex, con, int, wis, cha }` |
| `Char.Vitals` | When health or stamina changes | `{ hp, maxhp, ep, maxep, string: "H:hp/max S:sp/max" }`; stamina uses IRE's endurance fields `ep`/`maxep` (numbers, not IRE's strings) |
| `Char.Items.List` | Login (`inv`), every move (`room`), on request | `{ location, items: [{ id, name, attrib }] }` |
| `Char.Items.Add` / `.Remove` | An item or creature appears or goes | `{ location, item }` |
| `Char.Items.Update` | A carried item changes (stack size, worn) | `{ location: "inv", item }` |
| `Room.Info` | Every move, and when the place itself changes (an area evolves) | see below |
| `Room.WrongDir` | A move is refused | the direction, e.g. `"east"` |
| `Room.Players` | Every change of place | `[{ name, fullname }]`, other players only |
| `Room.AddPlayer` / `.RemovePlayer` | A player arrives or leaves | `{ name, fullname }` / `"Name"` |
| `Comm.Channel.List` | Login | `[{ name, caption, command }]`: say, yell, whisper, tell, gossip, ooc, faction |
| `Comm.Channel.Text` | Every chat line heard or spoken | `{ channel, talker, text }` (IRE, Mudlet) |
| `Comm.Channel` | Same | `{ chan, player, msg }` (Aardwolf, Smudgy) |
| `IRE.Time.List` / `.Update` | Login, then each game hour | `{ day, hour, minute, string }` as strings |
| `External.Discord.Status` | Every change of place | `{ details, state, game }` |

Item ids are the object's UUID, and part of a stack that is split off gets a new
one; creatures are `mob-<id>` and NPCs are `npc-<id>`. Attribute letters
follow IRE: `t` takeable, `c` container, `W` wearable, `w` worn, `l` wielded,
`m` creature. Fixtures carry no `t`. Names have colour codes removed.

### Room.Info

```json
{ "num": 1042, "name": "Cargo Bay 3", "zone": "Perihelion Bay", "area": "Perihelion Bay",
  "desc": "Crates are stacked...", "terrain": "inside", "exits": { "west": 1041 } }
```

- `num`: a room's number, or `"area:<q>:<r>:<id>"` for an outdoor area.
- `zone` is what Smudgy reads and `area` what IRE and Mudlet read.
- `desc` is not in any published spec. Clients ignore keys they don't know,
  and a script can copy it into the map. Smudgy's mapper does not read it.
- `terrain` is `"inside"` for rooms and absent outdoors.
- `exits` lists area exits and directed gateways that walking really uses.
  Outdoors, up and down are never listed, because they can't be walked.

## Client to server

| Message | Reply |
|---|---|
| `Char.Items.Inv` | `Char.Items.List` for `inv` |
| `Char.Items.Room` | `Char.Items.List` for `room` |
| `Char.Items.Contents "<id>"` | `Char.Items.List` for `rep<id>`, by the rules of `look in`: a container carried or worn, or the player's own locker. A closed one, or one on the floor, gets no reply. |
| `Comm.Channel.Players` | `[{ name, channels }]`: the channels the asker shares with each player. `faction` appears only on the asker's own entry: with two factions, marking allies would mark everyone else as a rival. |
| `IRE.Time.Request` | `IRE.Time.List` |
| `Char.Skills.Get` | With no group: `Char.Skills.Groups [{ name, rank }]`, the rank being the best the player holds in that group. With `{ group }`: `Char.Skills.List { group, list, descs }`, every skill in the group with its description. With `{ group, name }`: `Char.Skills.Info { group, skill, info }`, the player's value, rank and the description. An unknown group or skill gets no reply. |
| `External.Discord.Hello` | `External.Discord.Info {}` |
| `External.Discord.Get` | `External.Discord.Status` |

Unknown messages are ignored.

## Not provided, and why

- `Char.Login`: logging in over GMCP would bypass the gateway's
  password-guessing limits.
- `Char.Afflictions`, `Char.Defences`: the game has none of these yet.
- `Client.Media`: there are no sound files to serve.
- `IRE.Target`, `IRE.Tasks`, `IRE.Rift`, `IRE.Composer`: no matching features.
- `Comm.Channel.Start` / `.End`: IRE's markers for cutting chat out of the main
  window. Mudlet and Smudgy work from `Comm.Channel.Text` / `Comm.Channel`.
- MSSP over GMCP: no client in hand asks for it.

## Planned

- `RustMud.Event.*` for world events: see `design/events.md`.
