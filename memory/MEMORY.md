# Memory Index

Design and lore documents for RustMud. These are the authoritative files — committed to the repo.

- [World lore](lore_world.md) — planet history, Precursors, The Arrival, coherence field, PERI, Corporate, comm implants, relay towers
- [Biology](lore_biology.md) — triradial/hexaradial fauna, trihelix genetics, dual plant metabolism, monster tier hierarchy
- Mob generation engine — design doc was never committed (not in git history); the implementation and its comments are in `src/world/mob_gen.rs`
- [Character progression](design_progression.md) — multi-axis: skills, coherence attunement, faction, exploration, story milestones, remort
- [NPC / AI dialogue](design_npc_ai.md) — reactive/scripted/AI hybrid, TalkChannel enum, async delivery, locality rules, AiPendingCall
- [Power generation](design_power.md) — placeholder; relay towers, coherence taps, open questions
- [Economy](design_economy.md) — Bodega entity, barter + credits, PERI as bank, flat fee as credit sink, bounty bootstrap, uplink-gated credits, barter-only in the bush
- [Communication engine](design_comms.md) — say/yell/whisper/tell/gossip/ooc/faction channels, GameState.outbox delivery, minimal Faction model
