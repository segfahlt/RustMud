---
name: design-comms
description: Player communication engine — say/yell/whisper/tell/gossip/ooc/faction channels, outbox delivery mechanism
metadata:
  type: project
---

## Status: Implemented (basics)

Shipped: `say`, `yell`/`shout`, `whisper`, `tell`, `gossip`, `ooc`, `faction`. See `src/game/comms.rs` (`cmd_say` and neighbors) and `src/commands/registry.rs`.

## Delivery Mechanism: GameState.outbox

`execute()` still returns a single `(String, bool)` for the acting player — that contract didn't change. Cross-client delivery goes through a new `GameState.outbox: Vec<(u32, String)>` that command handlers push into for every *other* recipient. The connection layer (`src/bin/rustmud/`) drains it via `GameState::take_outbox()` right after each `execute()` call and sends a `GatewayMsg::Output` per entry — trivial because the game process holds one shared Unix-socket writer multiplexed by `client_id` for every connected player, so "send to an arbitrary other client" was already free, just unused until now.

This was chosen over changing `execute()`'s return signature (would touch all ~25 match arms) or a full event-queue system (over-built for what's needed). It's also the foundation for future room-broadcast events (e.g. "X arrives", "X leaves") — nothing else needed to add those later, just push to the same outbox.

## Channels

| Command | Locality | Notes |
|---|---|---|
| `say` | current location only | |
| `yell` (alias `shout`) | current location + adjacent areas | Areas only — bleeds via `Area.exits` (the area's own directional connections), not hex-neighbor math. Rooms don't bleed (no meaningful "adjacent room" concept for shouting yet). |
| `whisper <player> <msg>` | same location, private | Fails with "No one named '{target}' is here" if target isn't online OR isn't co-located — deliberately doesn't distinguish the two, so whisper can't be used to probe whether someone's online elsewhere. |
| `tell <player> <msg>` | anywhere, private | Uses the "comm implant" framing from [design_npc_ai.md](design_npc_ai.md) — no locality check. |
| `gossip <msg>` | global | Everyone online. |
| `ooc <msg>` | global | Mechanically identical to gossip; distinct tag (`[OOC]`) for out-of-character meta-chat convention. |
| `faction <msg>` | everyone online sharing sender's faction | See below. |

## Faction Model (minimal, new)

Added `src/faction.rs`: `enum Faction { Colonist, Corporate }`, `#[default]` Colonist. Distinct from `MonsterTemplate.faction` (a free-form `Option<String>` aggro-grouping field for mobs — unrelated, unused elsewhere in code).

- `Player.faction: Faction` (`src/mob/player.rs`) — cached at session start.
- `CharacterFile.faction: Faction` (`src/persist.rs`) — permanent, `#[serde(default)]` so existing character files load fine without it.
- Set on character creation (`src/bin/rustmud/characters.rs`, defaults to `Colonist`) and restored into `Player` on login (`restore_character`).

No command exists yet to *change* faction — out of scope for this pass. `Faction::Corporate` is reachable only by hand-editing a character file or a future admin/story-driven assignment mechanism.

## Built Since Initial Pass

- Room-level "arrives"/"leaves" broadcast on movement — implemented via the event core (`src/events.rs`, `presence` listener).
- Multi-player NPC conversation awareness — implemented in `src/npcs.rs`.

## Deferred / Not Built

- Yell bleed for Rooms (only Areas bleed today).
- `Comm` channel (PERI-relayed, range-gated by uplink/relay power) — depends on [design_power.md](design_power.md), which is still unstarted.
- Faction *assignment* mechanism (how/when a player becomes Corporate vs Colonist).
