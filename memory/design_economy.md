---
name: design-economy
description: Economy design — Bodega entity, barter + credits dual system, PERI as bank, uplink-gated credit access
metadata:
  type: project
---

## Core Rule

**Uplink access = credits available. No uplink = barter only.**

In Firstfall or near a powered relay tower: both barter and credits work.
Out in the bush with no relay: barter only, no exceptions.

## Bodega (first-class entity)

Trade inventory does not belong to the NPC — it belongs to the Bodega. The NPC is the gatekeeper who controls access.

```rust
struct Bodega {
    id:        String,
    name:      String,
    inventory: Vec<TradeEntry>,   // template_id, qty, buy_price, sell_price
    accepts:   Vec<String>,       // category or template IDs it will buy
    keeper:    Option<String>,    // NPC id OR player character id
}

struct NpcTemplate {
    ...
    bodega_id: Option<String>,   // if set, this NPC fronts that store
}
```

**Why separate:** Bodegas survive their NPC. Unmanned supply caches, locked crates, or player-owned shops all work with the same entity. Player-owned shops later just change `keeper` from an NPC id to a player character id — no new system needed.

Bodegas display both barter prices and credit prices. Players choose at transaction time. Frontier Bodegas with no uplink are automatically barter-only.

## Currency: Credits

- **Stored in PERI** as a ledger entry, accessed via comm implant
- No physical currency exists
- Transactions require active PERI uplink (Firstfall or powered relay tower)
- `balance` command works anywhere (comm implant cached display) but cannot transact without uplink

### Transaction Fee

- **Flat fee per transaction** (not percentage)
- Fee is a **credit sink** — goes nowhere, not transferred to any faction
- Lore: PERI charges for ledger computation overhead
- Effect: discourages credits for small/frequent trades (use barter), negligible for large transactions
- Corporate does NOT get a cut — this is intentional and they're unhappy about it

### Commands

```
balance              — view balance (works anywhere, cached via implant)
pay <player> <amt>   — transfer credits, costs fee, requires uplink
bounties             — list active PERI bounties
claim <bounty_id>    — submit completion, PERI verifies and pays
```

## New Player Bootstrap

Two mechanisms:

1. **Arrival stipend** — 20–30 credits deposited by PERI on character creation, framed as "mission allocation from colonial fund"
2. **PERI bounty board** — PERI posts bounties for field data it needs (area surveys, fauna counts, biological samples, ground-truth map uploads). Pays from colonial mission fund. New players do real useful work, earn starting capital, improve `kb`/`wmap` in the process.

Bounties create natural early social interaction as multiple players chase the same tasks.

## Uplink Geography and Credits

- **Firstfall:** always uplink access, pay fee only
- **Powered relay tower in range:** same as Firstfall
- **Unpowered relay tower:** no access — tower is inert
- **Wilderness with no relay:** barter only, credits inaccessible

This makes relay towers economically valuable beyond comm access — they extend the credit economy into frontier areas. See [design_power.md](design_power.md) for power generation.

## Corporate Risk (future story beat)

PERI holds the ledger. Corporate technically has administrative access to PERI's systems. Whether Corporate can view transaction histories, freeze accounts, or impose fees through their admin channel is unresolved. Keep as a political/story lever for later.

## Connection to [design_npc_ai.md](design_npc_ai.md)

NPCs who run Bodegas are still full NPC entities with dialogue, faction standing, AI integration etc. The Bodega is just an attached data entity. Talking to the NPC gates trade access; the actual transaction logic lives in the Bodega.
