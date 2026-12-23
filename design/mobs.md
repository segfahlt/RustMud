# Mobs — Dynamic Regions, Ecology & Life Cycles

Status: **Ready for Phase 1** — all 6 design questions settled (2026-12-22).

Builds on what already exists:
- `MonsterTemplate` (`src/world/mob_template.rs`) — species definition (stats, loot, food-chain tier, flags, `teaches`)
- `MonsterInstance` (`src/mob/monster.rs`) — live individual
- `src/world/mob_gen.rs` — procedural alien species generation from biome, coherence, visits, and existing tiers
- `src/clock.rs` — persistent in-game clock and tick loop
- `memory/lore_biology.md` — triradial/hexaradial symmetry, trihelix + field locus, dual plant metabolism

---

## Core Goals

1. **No classic spawn points.** Creatures are not pinned to a room or area with a respawn timer. Populations emerge dynamically at the **region/zone** level based on biome, coherence, human pressure (area evolution stage), and food-chain balance.
2. **Living populations, not vending machines.** Creatures age, mate, bear young, migrate between areas in their region, and eventually die of old age (or predation / players).
3. **Ecosystem feedback.** Grazers support predators; clearing a zone shifts coherence and leaves room for new species or different tiers.

---

## Proposed Model

### 1. Species vs. Individual

- **`MonsterTemplate`** represents a **species** (already generated procedurally in `mob_gen.rs` or hand-written in data files). Species gain a `lifecycle` config (draft):
  - `juvenile_days`, `adult_days`, `lifespan_days` (in game days; 1 game day = 2 real hours by default)
  - `gestation_days` / `mate_cooldown_days`
  - `litter_min` / `litter_max`
  - `carrying_capacity` (per zone, by tier or species)
  - `reproduction` mode (see open questions)
- **`MonsterInstance`** represents an **individual** with:
  - `age_game_days: f32` (or `birth_game_ms: u64` derived from `GameClock`)
  - `stage: LifeStage` (`Juvenile` | `Adult` | `Elder`)
  - `sex` / morph (depending on the reproduction model chosen)
  - `mate_cooldown_until_ms: u64`
  - `parent_ids: Vec<u32>` (optional, for lineage / Xenobiology)
  - Individual stat scale derived from `stage` (e.g., Juvenile 0.4× HP/damage, Adult 1.0×, Elder 0.8× HP / slight stat shifts)

### 2. Region-Based Dynamic Spawning

- Instead of per-room `spawns` + `respawn_secs`, each **zone** (hex cell) tracks its living population against a **carrying capacity** shaped by:
  - Biome and coherence (higher coherence supports more exotic/coherence-tier fauna)
  - Area evolution stage (heavily trafficked roads/settlements push wildlife outward)
  - Existing food-chain mix (grazer base supports predators; apex stays rare)
- When a zone is below capacity on a simulation tick (or when a player enters a freshly visited zone):
  - Either an existing species **immigrates** from a neighboring zone / spawns into a suitable outdoor area, or
  - `mob_gen::generate()` introduces a **new species** for that biome/coherence profile (as it already does today).
- **No teleporting into indoors/safe rooms:** buildings stay safe unless explicitly flagged or invaded.

### 3. Life Cycle

On each `GameClock` tick (using elapsed in-game time):
1. **Aging:** Individuals advance toward `Juvenile → Adult → Elder`.
2. **Natural death:** Elders past `lifespan_days` die of old age (leaving a corpse/drops briefly before decaying, returning resources to the world).
3. **Display:** `look` and `examine` reflect stage (e.g., *"a young \<species\>"*, *"an elder \<species\>"*), and examining different stages could train Xenobiology differently.

### 4. Mating & Reproduction

- When two eligible `Adult`s of the same species share an outdoor area (and both are off cooldown, and the zone is below carrying capacity):
  - They mate (optional brief gestation timer) and spawn `litter_min..=litter_max` `Juvenile` offspring at that area.
  - Offspring inherit the species template.
  - **Coherence twist (optional):** in high-coherence zones, offspring have a small chance of a minor trait drift (size, integument, coherence pulse) reflecting the lore's field-locus biology.
- **Population brake:** Carrying capacity + mate cooldown + food-chain predation prevent runaway population growth.
- **Persistence:** Living individuals (location, age, stage, HP, cooldowns) must be saved in `data/save/state.json` so a reboot never resets an ecosystem.

### 5. Movement / Wandering (minimal first step)

- On tick, non-stationary creatures can move between connected outdoor areas inside their zone (and occasionally cross into adjacent zones when migrating or seeking mates/food).
- Mobs do not enter buildings (unless explicitly allowed later).

---

## Phased Build Order (Draft)

1. **Data model & persistence:** `LifeStage`, age/birth time, cooldowns, carrying capacity, and saving live `MonsterInstance`s in `state.json`.
2. **GameClock tick loop:** aging, stage transitions, natural death (with drops), and region-based population replenishment (no fixed respawn points).
3. **Mating & offspring:** adult pairing, cooldown, litter spawning, and `look`/`examine` stage text.
4. **Wandering & predation (optional bridge into combat):** outdoor area movement, predator-vs-grazer pressure.
5. **Combat loop:** `kill`, `flee`, initiative, attack/defense, damage, corpses, death/cloning ([death.md](death.md)).

---

## Open Questions

1. **Alien reproduction model:** **Decided (2026-12-22): any two adults** of the same species can mate (fits alien triradial biology and keeps population recovery simpler).
2. **Time scale:** **Decided (2026-12-22): fast childhood, long adulthood** (dangerous planet). Starting tunable defaults in game days (1 game day = 2 real hours): e.g. grazer Juvenile `0–2`, Adult `2–20`, Elder `20–25`; scaled longer for higher food-chain tiers.
3. **Offline aging / catch-up:** **Decided (2026-12-22): only tick while the server is running** (so downtime never wipes out an ecosystem).
4. **Carrying capacity & extinction:** **Decided (2026-12-22): not a special case** — region-based random spawning naturally refills zones below carrying capacity.
5. **Static `mobs` lists vs. zone spawn pools:** **Decided (2026-12-22):** zone files specify **what** can spawn in the zone (a region pool), never **where**. The spawn engine decides placement based on how wild or tame each area is (evolution stage), traffic, coherence, and biome.
6. **Trait drift / mutations:** **Decided (2026-12-22): defer to a follow-up.** Phase 1 offspring inherit their species template and scale stats by `LifeStage` only; later, add a small `IndividualTraits` struct (`hp_scale`, `dmg_scale`, `coherence_touched`) inherited from parents with small noise + a coherence-based mutation chance.
