# Memory Index

Working design and lore notes committed to the repo. Where these overlap with `lore/` or `design/` (and `src/`), **`lore/` is the canonical player-facing archive and `design/` + `src/` are authoritative for implemented systems**.

- [World lore](lore_world.md) — summary of planet history, Precursors, The Arrival, coherence field, PERI, Corporate, comm implants, relay towers (expanded in `lore/`)
- [Biology](lore_biology.md) — summary of triradial/hexaradial fauna, trihelix genetics, dual plant metabolism, monster tier hierarchy (expanded in `lore/`)
- Mob generation engine — design doc was never committed (not in git history); the implementation and its comments are in `src/world/mob_gen.rs`
- [Character progression](design_progression.md) — multi-axis: skills, coherence attunement, faction, exploration, story milestones, remort
- [NPC / AI dialogue](design_npc_ai.md) — **superseded** by `design/npcs.md`, `design/ai.md`, `src/npcs.rs`, and `src/ai.rs`
- [Power generation](design_power.md) — placeholder; relay towers, coherence taps, open questions
- [Economy](design_economy.md) — Bodega entity, barter + credits, PERI as bank, flat fee as credit sink, bounty bootstrap, uplink-gated credits, barter-only in the bush *(note: conflicts with `design/economy.md`; reconcile before implementation)*
- [Communication engine](design_comms.md) — say/yell/whisper/tell/gossip/ooc/faction channels, GameState.outbox delivery, minimal Faction model
